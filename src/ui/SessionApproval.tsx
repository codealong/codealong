// Approval prompts, plan reviews, and interactive question flows shown above SessionReply's composer.

import { useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { acceptAllAhead, answerAhead, answerHeldAhead } from '../ahead';
import { dismissSuggestions, openUrl, sessionPending } from '../api';
import { shortOf } from '../devices';
import { answersDraft, readAnswers, readDraft, writeDraft } from '../drafts';
import type { MoveFollow } from '../handoff';
import { HARNESS_APP, sessionPlace } from '../harness';
import { REPLY_CHORDS } from '../menus';
import { chordPressed, held } from '../platform';
import { advanceClickHint, clickAdvances, type QueueAdvance } from '../queue';
import { askedOf, calledOf, foldQuestions, showCall, useQuestionsFolded } from '../questionsBox';
import { errorText } from '../report';
import { readStored, strings, writeStored } from '../stored';
import { refreshTheirs } from '../terminals';
import { plainOf } from '../threadFind';
import type { AnswerResult, Answers, HeldMessage, Pending, Question, Session, Suggestions } from '../types';
import { CodeBlock } from './CopyButton';
import { ImagesFrom } from './DescriptionEditor';
import { dialogUp } from './focusTrap';
import { HeldMessages, useHeldMessages } from './HeldMessages';
import { LetOutThere, thereCopy } from './LetOutThere';
import { Markdown, MarkdownLine } from './Markdown';
import { Button, cx, Icon, Rich } from './primitives';
import { editingText, FoldQuestions, givenBack, QuestionList, QuestionSteps, stillOffered, useQuestionDraftSync, useQuestionPicks, writeAnswersDraft } from './QuestionList';
import { QuestionsCard } from './QuestionsCard';
import { RunContext } from './RunButton';
import { boundedSet } from './replyWays';
import { scheduleAskCopy, ScheduleAskLine, ScheduleCommands } from './ScheduleAsk';
import { SessionLink } from './SessionLink';
import { SuggestedPicks, SuggestionNote, useNoteOpen } from './SuggestedReplies';

/** Where an unanswerable approval asks you to go when the session runs on another device:
 *  sessions there can't open in a terminal on this Mac, and `terminal` is this Mac's configured
 *  terminal rather than the remote device's. Null for a session on this device. */
export function remoteAnswerWhere(s: Session, deviceName?: string): string | null {
  const on = deviceName ?? (shortOf(s.key) ? 'its device' : null);
  if (!on) return null;
  const place = s.hosted ? null : s.hostApp ? s.hostApp.name : s.surface === 'app' ? HARNESS_APP[s.harness] : s.terminal;
  return place ? `Answer in ${place} on ${on}` : `Answer on ${on}`;
}

/** Why `pending` isn't answered in this window: its harness takes no answer from Codealong, or it's
 *  a message leaving a boundary for another machine, which only the machine it's on and your phone
 *  answer (letout/there.rs). */
function cannotHere(pending: Pending, s: Session): string | null {
  return pending.cannot ?? (pending.leaves?.there && shortOf(s.key) ? 'Only you send it, on its own machine or from your phone.' : null);
}

/** Footer for a read-only prompt answered outside Codealong: shows where to go on another device,
 *  the harness's own note when the engine says the session can't be opened here (`Session.noOpen`),
 *  or an Open button for a local terminal or harness app. */
function ElsewhereFoot({ session, where, remoteWhere, cannot, note, onOpen }: {
  session: Session;
  where: string;
  remoteWhere: string | null;
  cannot: string;
  note: { text: string; error: boolean } | null;
  onOpen: () => void;
}) {
  const noOpen = !!remoteWhere || !!session.noOpen;
  return (
    <div className="ca-composer-foot">
      <span className="ca-composer-note" title={remoteWhere ? cannot : undefined}>
        {note?.text ?? remoteWhere ?? (noOpen ? cannot : undefined)}
      </span>
      {!noOpen && (
        <Button variant="primary" size="sm" icon="arrow-up-right" title={cannot} onClick={onOpen}>
          Answer in {where}
        </Button>
      )}
    </div>
  );
}

interface ApprovalProps {
  session: Session;
  terminal: string;
  /** The device the session runs on, when that's another of yours: it can't open here. */
  deviceName?: string;
  onOpen: () => void;
  /** After an answer went through, with what happened. */
  onAnswered?: (said: string) => void;
  /** ⌘⏎ allows and ⌘⌫ denies from anywhere in the window, where the keyboard is the way in
   *  (the waiting window, the notch). */
  keys?: boolean;
  /** Hands the box the call's keys (null while there's nothing to answer here): ⌘⏎ allows,
   *  then goes on to the next where `advance` is set, and ⌘⌫ denies. Questions hand it
   *  only `denySaying`. */
  onKeys?: (keys: CallKeys | null) => void;
  /** Advances the queue when settling this prompt (`queue.ts`). */
  advance?: QueueAdvance;
  /** Follows an allowed move confirmation in place once its copy lands on the board. */
  onFollowMove?: (copy: Promise<MoveFollow>) => void;
}

/** What the box's keys do to the call a session waits on, or the questions it asks. */
export interface CallKeys {
  /** None for a call that can't be allowed just this once (`Pending.noOnce`), and for questions,
   *  which take picks. */
  allow?: () => void;
  /** None for questions: declining them without words is their Decline button's. */
  deny?: () => void;
  /** Denies it, or declines the questions, telling it `words` instead, then with `next` goes on
   *  as an allow does: why that didn't go, or null once it did. */
  denySaying: (words: string, next: boolean) => Promise<string | null>;
  /** It's questions it asks, not a call. */
  asked?: boolean;
}

/** An answer that didn't go: why, when the session began waiting on the call it was for, and the
 *  answers given to its questions. */
interface Unanswered {
  since: number | null;
  why: string;
  answers?: Answers;
}

/** The last answer to each session that didn't go. An answer that lets it go on shows it working
 *  at once (`answerAhead`), which takes its box away, so the box that shows as it waits on that
 *  call again says why, with the picks and words it had. */
const unanswered = new Map<string, Unanswered>();
const unansweredHeard = new Set<() => void>();

function sayUnanswered(key: string, said: Unanswered | null): void {
  if (said) boundedSet(unanswered, key, said);
  else if (!unanswered.delete(key)) return;
  for (const heard of unansweredHeard) heard();
}

function hearUnanswered(heard: () => void): () => void {
  unansweredHeard.add(heard);
  return () => unansweredHeard.delete(heard);
}

/** The last answer to the session that didn't go, while it still waits on the call it was for. */
function useUnanswered(s: Session): Unanswered | null {
  const said = useSyncExternalStore(hearUnanswered, () => unanswered.get(s.key));
  return said && said.since === (s.statusSince ?? null) ? said : null;
}

/** The questions whose answers the session's record keeps as yours, which its thread then shows as
 *  they're given (`answerAhead`): not a dialog of its harness's own nor a form's to fill in, which
 *  it doesn't, and what one of those takes can be a secret. Claude Code's questions in a session
 *  Codealong runs come as a form too, whose fields ask nothing more of an answer. */
export function recordedQuestions(pending: Pending | null | undefined): Question[] | undefined {
  if (!pending?.questions || pending.exiting || pending.dialog) return undefined;
  return pending.questions.some((q) => q.form && Object.values(q.form).some(Boolean)) ? undefined : pending.questions;
}

/** Text message returned by `session_answer`, whether plain or a `MovedAnswer`. */
function answerText(res: AnswerResult): string {
  return typeof res === 'string' ? res : res.message;
}

/** What a `session_answer` result means for following a confirmed move in place: exact copy key
 *  when known, `'origin'` for a confirmed async move, or `null` when the source stayed open. */
function moveFollowOf(res: AnswerResult, fromKey: string): MoveFollow {
  if (typeof res === 'string' || !res.moved) return null;
  return res.key && res.key !== fromKey ? { kind: 'key', key: res.key } : { kind: 'origin' };
}

/** Starts following a confirmed move in place without advancing away to the next session,
 *  returning the settlement callback to feed with `session_answer`'s result (or null on failure). */
function startMoveFollow(
  follow: ((copy: Promise<MoveFollow>) => void) | undefined,
  pending: Pending | null | undefined,
  answer: 'allow' | 'deny' | 'always',
  advances: boolean,
  fromKey: string,
): ((res: AnswerResult | null) => void) | undefined {
  if (!follow || answer !== 'allow' || !pending?.moveTo || advances) return undefined;
  let resolve: (to: MoveFollow) => void = () => {};
  follow(new Promise<MoveFollow>((r) => (resolve = r)));
  return (res) => resolve(res ? moveFollowOf(res, fromKey) : null);
}

/** The links to open that a box opened (`useLinkAsk`), by session, request and instance, the
 *  latest last. Kept in storage, not in the box: the browser coming forward hides the peek and
 *  closes the notch, and the box that shows again, there or in another window, offers Continue. */
const LINKS_OPENED = 'codealong.linksOpened';
const LINKS_KEPT = 50;
const NONE_OPENED: string[] = [];

/** A link an MCP server asks you to open (`Pending.link`: Codex's ChatGPT apps asking you to sign
 *  in to one, or reconnect it). Opening it is the box's to do, not its agent's, and the agent tries
 *  again as soon as it's allowed, so the box's Allow opens it first, in the browser profile signed
 *  in to the session's account, and only once it's open tells its agent you've been there
 *  (Continue). */
function useLinkAsk(s: Session, pending: Pending | null | undefined, onError: (why: string) => void) {
  const [, heard] = useState(0);
  const link = pending?.link && !pending.cannot ? pending.link : null;
  const asked = link && pending ? `${s.key}|${pending.id}|${pending.instance ?? ''}` : null;
  const opened = !!asked && readStored(LINKS_OPENED, strings, NONE_OPENED).includes(asked);
  const open = (): Promise<string | null> => {
    if (!link || !asked) return Promise.resolve(null);
    return openUrl(link, s.account).then(
      () => {
        const kept = readStored(LINKS_OPENED, strings, NONE_OPENED).filter((a) => a !== asked);
        writeStored(LINKS_OPENED, strings, [...kept, asked].slice(-LINKS_KEPT));
        heard((n) => n + 1);
        return null;
      },
      (e: unknown) => {
        const why = errorText(e);
        onError(why);
        return why;
      },
    );
  };
  return { asks: !!link, opened, open };
}

/** A session waiting on you: what it wants to do, with Allow and Deny when it can be answered here. */
export function Approval({ session: s, terminal, deviceName, onOpen, onAnswered, keys, onKeys, advance, onFollowMove }: ApprovalProps) {
  const [pending, setPending] = useState<Pending | null | undefined>(undefined);
  const [refresh, setRefresh] = useState(0);
  const [busy, setBusy] = useState(false);
  const [told, setNote] = useState<{ text: string; error: boolean } | null>(null);
  const failed = useUnanswered(s);
  const note = told ?? (failed ? { text: failed.why, error: true } : null);
  const heldMessages = useHeldMessages(s.key, pending, setPending, busy, (text) => setNote({ text, error: true }));
  const resetHeldRef = useRef(heldMessages.reset);
  resetHeldRef.current = heldMessages.reset;
  // Asked again when its line changes too: what it asks can reach Codealong a moment after the
  // session says it waits (the plugin's hook, a background job's record), and the line says so.
  // And when it does something while it waits, which can leave its line as it was: a background
  // job's report lets out the question its transcript held back, and with it the questions can be
  // answered here. `s.heldStamp` also triggers a refresh whenever Codealong's outbox adds,
  // discards, or replaces a held message for this session.
  useEffect(() => {
    let live = true;
    sessionPending(s.key)
      .then((p) => {
        if (!live) return;
        setPending(p);
        resetHeldRef.current();
      })
      .catch(() => live && setPending(null));
    return () => {
      live = false;
    };
  }, [s.key, s.statusSince, s.excerpt, s.lastActivity, s.heldStamp, refresh]);

  const { list: heldList, discard: discardHeld } = heldMessages;
  const link = useLinkAsk(s, pending, (text) => setNote({ text, error: true }));

  /** Shared delivery wrapper for answering a pending request (with choices, Allow/Deny, or a held
   *  message): clears the saved question draft, marks the call answered, or records why it failed.
   *  When `onMoveResult` is set (an in-place move confirmation), post-answer dismissal (`onAnswered`)
   *  is skipped so Peek stays open until the destination copy lands on the board. */
  const runAnswer = (
    deliver: (pendingId: string) => Promise<AnswerResult>,
    then?: (said: string) => void,
    answers?: Answers,
    onMoveResult?: (res: AnswerResult | null) => void,
  ): Promise<string | null> => {
    if (!pending || busy) {
      onMoveResult?.(null);
      return Promise.resolve(busy ? 'It’s still answering the last one.' : 'It isn’t waiting on anything Codealong can answer.');
    }
    setBusy(true);
    setNote(null);
    sayUnanswered(s.key, null);
    const since = s.statusSince ?? null;
    // Answering a held peer message (especially denying the first of several) may advance to the
    // next queued held message while the session's board metadata stays unchanged.
    const refreshDelta = Number(!!pending.message);
    return deliver(pending.id)
      .then((res) => {
        const said = answerText(res);
        // The call is answered, so the answers kept for its questions go (`Questions`).
        writeDraft(answersDraft(s.key), '');
        setNote({ text: said, error: false });
        setPending(null);
        setRefresh((n) => n + refreshDelta);
        onMoveResult?.(res);
        if (!onMoveResult) onAnswered?.(said);
        then?.(said);
        return null;
      })
      .catch((e: unknown) => {
        const why = errorText(e);
        setNote({ text: why, error: true });
        sayUnanswered(s.key, { since, why, answers });
        onMoveResult?.(null);
        return why;
      })
      .finally(() => setBusy(false));
  };

  const followRef = useRef(onFollowMove);
  followRef.current = onFollowMove;
  const advanceRef = useRef(advance);
  advanceRef.current = advance;

  /** Captures the queue's advance callback when an action begins so a mid-flight re-render cannot
   *  drop it before `session_answer` resolves. */
  const nextStep = (go: boolean): ((said: string) => void) | undefined => {
    const onDone = go ? advanceRef.current?.onDone : undefined;
    return onDone ? (said) => onDone(said) : undefined;
  };

  /** Answers the call; resolves with why that didn't go, or null once it did. A deny with
   *  `message` tells it what to do instead. One that lets it go on shows it working at once, so
   *  this box may be gone before it's in; the window goes on once it is. */
  const answer = (a: 'allow' | 'deny' | 'always', then?: (said: string) => void, answers?: Answers, message?: string): Promise<string | null> => {
    // A link to open is opened before it's allowed, and the box stays for Continue.
    if (a === 'allow' && link.asks && !link.opened) return link.open();
    const onMoveResult = startMoveFollow(followRef.current, pending, a, !!then, s.key);
    const term = pending?.terminal;
    return runAnswer(
      (id) =>
        answerAhead(s, id, a, answers, message, recordedQuestions(pending)).then((res) => {
          refreshRemoteRun(s.key, a, term);
          return res;
        }),
      then,
      answers,
      onMoveResult,
    );
  };

  const answerWithHeld = (heldId: string, e?: Pick<MouseEvent, 'metaKey' | 'ctrlKey'>) => {
    void runAnswer((id) => answerHeldAhead(s, id, heldId, pending?.instance), nextStep(clickAdvances(advanceRef.current, e, true)));
  };

  const acceptAll = (e?: Pick<MouseEvent, 'metaKey' | 'ctrlKey'>) => {
    void runAnswer(() => acceptAllAhead(s), nextStep(clickAdvances(advanceRef.current, e, true)));
  };

  const asks = !!pending?.questions?.length;
  const cannot = pending && cannotHere(pending, s);
  // Questions take picks, so ⌘⏎ doesn't allow them from the box.
  const answerable = !!pending && !cannot && !asks;
  // Nor does it allow a call its agent lets through only from now on.
  const allowable = answerable && !pending.noOnce;
  const allowRef = useRef(answer);
  allowRef.current = answer;
  useEffect(() => {
    if (!keys || !answerable) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || !held(e, 'Cmd') || dialogUp()) return;
      // With the keyboard anywhere in the window, as from the box: ⌘⏎ allows and goes on, and
      // ⌘⌫ denies, unless it's deleting words you wrote.
      if (e.key === 'Enter') {
        e.preventDefault();
        if (allowable) void allowRef.current('allow', nextStep(true));
      } else if (e.key === 'Backspace' && !editingText(e.target)) {
        e.preventDefault();
        void allowRef.current('deny');
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [keys, answerable, allowable]);
  // Questions take only words from the box, which decline them: what you write there may be
  // something other than an answer, and your own answer to a question goes in its own box.
  const declinable = !!pending && !cannot && asks;
  useEffect(() => {
    if (!onKeys) return;
    const denySaying = (words: string, next: boolean) => allowRef.current('deny', nextStep(next), undefined, words);
    onKeys(answerable ? { allow: allowable ? () => void allowRef.current('allow', nextStep(true)) : undefined, deny: () => void allowRef.current('deny'), denySaying } : declinable ? { denySaying, asked: true } : null);
    return () => onKeys(null);
  }, [onKeys, answerable, allowable, declinable]);

  // Choices another session picked for the questions it asks (`codealong session suggest
  // --pick`), until you dismiss them: they go from here at once, and from the session's Mac after.
  const [dismissed, setDismissed] = useState<number | null>(null);
  const picked = s.suggestions?.picks && Object.keys(s.suggestions.picks).length > 0 && dismissed !== s.suggestions.at ? s.suggestions : null;
  const pickedNote = useNoteOpen(picked);
  const dismissPicked = () => {
    if (!picked) return;
    setDismissed(picked.at);
    dismissSuggestions(s.key).catch((e: unknown) => {
      setDismissed(null);
      setNote({ text: errorText(e), error: true });
    });
  };

  // The call it shows, which the conversation above leaves out its line for (questionsBox.ts), and
  // its questions' box minimized to its head, to read the conversation above while you think.
  const showing = pending ? pending.id : null;
  const asked = pending ? (pending.questions?.length ? askedOf(pending.questions) : calledOf(pending.label, pending.input)) : '';
  useEffect(() => (showing === null ? undefined : showCall(s.key, showing, asked)), [s.key, showing, asked]);
  const asking = pending?.questions?.length ? pending.id : null;
  const folded = useQuestionsFolded(s.key, asking);
  const fold = (on: boolean) => {
    if (asking !== null) foldQuestions(s.key, asking, on);
  };

  const where = sessionPlace(s, terminal);
  const remoteWhere = remoteAnswerWhere(s, deviceName);
  // Questions that can only be answered where it runs still show here, to read before you go.
  if (pending && cannot && pending.questions?.length) {
    return (
      <QuestionsCard owner={s.key} card={pending.id} folded={folded} className="is-elsewhere">
        {folded ? (
          <FoldedQuestions question={pending.questions[0].question} more={pending.questions.length - 1} held={heldList.length} onFold={fold} />
        ) : (
          <>
            <div className="ca-approval-head">
              {picked && <SuggestedPicks suggestions={picked} note={pickedNote} onDismiss={dismissPicked} />}
              <FoldQuestions folded={false} onFold={fold} />
            </div>
            <SuggestionNote suggestions={picked} note={pickedNote} />
            <ImagesFrom.Provider value={shortOf(s.key)}>
              <QuestionList questions={pending.questions} suggested={picked?.picks} why={picked?.why} />
            </ImagesFrom.Provider>
            <HeldMessages session={s} held={heldList} busy={busy} onDiscard={discardHeld} />
            <ElsewhereFoot session={s} where={where} remoteWhere={remoteWhere} cannot={cannot} note={note} onOpen={onOpen} />
          </>
        )}
      </QuestionsCard>
    );
  }
  // A held message or a call that can only be answered where it runs still shows here, to read
  // first: the Claude app's own approvals (its browser's sites) are answered only there.
  if (pending && cannot) {
    return (
      <div className="ca-composer is-approval is-elsewhere">
        <ApprovalRequest key={pending.id} pending={pending} session={s} icon={pending.message ? 'message-circle' : pending.leaves ? 'lock' : 'alert'} prose={pending.message} />
        <HeldMessages session={s} held={heldList} busy={busy} onDiscard={discardHeld} />
        {/* A message Codealong holds isn't answered where its session runs. */}
        <ElsewhereFoot session={s} where={where} remoteWhere={pending.leaves?.there ? cannot : remoteWhere} cannot={cannot} note={note} onOpen={onOpen} />
      </div>
    );
  }
  if (!pending) {
    const noOpen = !!remoteWhere || !!s.noOpen;
    const fallback = remoteWhere ?? (noOpen ? (s.hostApp ? `Runs in ${s.hostApp.name}; answer it there.` : 'Running in another app; answer it there.') : undefined);
    return (
      <div className="ca-composer is-waiting">
        <span>{note?.text ?? (pending === null ? fallback : undefined)}</span>
        {!noOpen && (
          <Button size="sm" icon="arrow-up-right" onClick={onOpen}>
            Answer in {where}
          </Button>
        )}
      </div>
    );
  }
  if (pending.questions?.length) {
    return (
      <Questions
        key={pending.id}
        session={s}
        draft={answersDraft(s.key)}
        call={pending.id}
        questions={pending.questions}
        held={heldList}
        onUseHeld={pending.exiting || pending.dialog || pending.noMessageAnswer || pending.questions.some((q) => q.form?.choicesOnly || q.form?.secret || q.form?.hint) ? undefined : answerWithHeld}
        onDiscardHeld={discardHeld}
        keys={keys}
        advance={advance}
        busy={busy}
        note={note}
        given={failed?.answers}
        suggested={picked}
        onDismissSuggested={dismissPicked}
        onAnswer={(answers, on) => answer('allow', nextStep(on), answers)}
        onDecline={(on) => answer('deny', nextStep(on))}
        exiting={!!pending.exiting}
        dialog={!!pending.dialog}
        form={s.hosted ? { says: pending.input, session: s } : undefined}
        folded={folded}
        onFold={fold}
      />
    );
  }
  const copy = approvalCopy(pending, s, link.opened, deviceName);
  // A confirmed move stays to follow its copy in place on plain click; ⌘-click / ⌘⏎ advances.
  const promptAllow = !pending.moveTo;
  return (
    <div className={cx('ca-composer is-approval', pending.leaves?.there && 'is-there')}>
      <ApprovalRequest key={pending.id} pending={pending} session={s} icon={copy.icon} head={copy.head} prose={copy.prose} />
      <HeldMessages session={s} held={heldList} busy={busy} onDiscard={discardHeld} />
      <div className="ca-composer-foot">
        <span className={cx('ca-composer-note', (note?.error || (!note?.text && copy.warn)) && 'is-error')}>{busy ? copy.busy : (note?.text ?? copy.says)}</span>
        <Button size="sm" kbd={['⌘', '⌫']} disabled={busy} title={advanceClickHint(copy.denies, advance, false)} onClick={(e) => answer('deny', nextStep(clickAdvances(advance, e, false)))}>
          {copy.denyLabel ?? 'Deny'}
        </Button>
        {pending.always && (
          <Button size="sm" disabled={busy} title={pending.alwaysRule ?? advanceClickHint('Allows this call, and calls like it from now on.', advance, true)} onClick={(e) => answer('always', nextStep(clickAdvances(advance, e, true)))}>
            {copy.alwaysLabel}
          </Button>
        )}
        {canOfferAcceptAll(s, pending) && (
          <Button size="sm" icon="bolt" disabled={busy} title={advanceClickHint(ACCEPT_ALL_CARD_TITLE, advance, true)} onClick={acceptAll}>
            Accept all
          </Button>
        )}
        {link.opened && (
          <Button size="sm" disabled={busy} title="Open the link again" onClick={() => void link.open()}>
            Open again
          </Button>
        )}
        {!pending.noOnce && (
          <Button variant="primary" size="sm" icon={copy.allowIcon} kbd={['⌘', '⏎']} disabled={busy} title={advanceClickHint(copy.allows, advance, promptAllow)} onClick={(e) => answer('allow', nextStep(clickAdvances(advance, e, promptAllow)))}>
            {copy.allowLabel}
          </Button>
        )}
      </div>
    </div>
  );
}

const ACCEPT_ALL_CARD_TITLE = 'Allow this call and have Codealong automatically allow future tool-call permission prompts in this session (plans, questions and links still ask).';

/** Whether the approval card offers Codealong's per-session Accept all button: only standard
 *  hosted ACP tool-call prompts (never plans, auth links, Codealong security gates, or asks-first
 *  bots). */
function canOfferAcceptAll(s: Session, pending: Pending): boolean {
  return (
    !!s.hosted &&
    !s.acceptAll &&
    !s.bot?.asksFirst &&
    !pending.cannot &&
    !pending.noOnce &&
    !pending.plan &&
    !pending.link &&
    !pending.questions?.length &&
    !/^(?:ask_question|AskUserQuestion)(?: · |$)/.test(pending.label) &&
    !pending.terminal &&
    !pending.schedule &&
    !pending.moveTo &&
    !pending.read &&
    !pending.leaves &&
    !pending.wake &&
    !pending.message
  );
}

/** Re-reads a remote Mac's session terminals right after allowing a `Run in your terminal` prompt. */
function refreshRemoteRun(key: string, answer: 'allow' | 'deny' | 'always', terminal: Pending['terminal']): void {
  if (answer === 'allow' && terminal && shortOf(key)) refreshTheirs(key);
}

/** The copy for what would leave the boundary its session is in: a message to a session outside it,
 *  which resumes that session where it has stopped (`wake`), as a message held on the stopped
 *  session itself does (`Pending.wake`), or to another of your machines (`there`), or a question
 *  to a teammate, which names no session (letout.rs `Question`). */
function leavesCopy({ key, group, wake, there }: NonNullable<Pending['leaves']>): ReturnType<typeof approvalCopy> {
  const shared = { icon: 'lock', head: null, prose: true, warn: false, alwaysLabel: 'Always', allowIcon: 'send' } as const;
  if (!key) {
    return {
      ...shared,
      says: `Your teammate is outside the boundary ${group} this session is in. Ask sends them this question, as your agent’s.`,
      denies: 'Keep it in the boundary: its agent is told it wasn’t asked, or write below what to do instead',
      allows: 'Ask your teammate this',
      allowLabel: 'Ask',
      busy: 'Asking…',
    };
  }
  const denies = 'Keep it in the boundary: its agent is told it wasn’t sent, or write below what to do instead';
  if (there) return { ...shared, denies, ...thereCopy(there, Date.now()) };
  if (wake) {
    const why = wake.escalates ? 'It skips permission prompts (this session doesn’t).' : 'It isn’t running.';
    return {
      ...shared,
      icon: wake.escalates ? 'alert' : 'lock',
      says: `${why} Resumes ${wake.place} with this message, in Codealong’s name.`,
      warn: !!wake.escalates,
      denies,
      allows: `Resume that session ${wake.place} and send it this message, out of the boundary`,
      allowLabel: 'Resume & send',
      busy: 'Resuming…',
    };
  }
  return {
    ...shared,
    says: `It’s outside the boundary ${group} this session is in. Send lets this message out to it, in Codealong’s name.`,
    denies,
    allows: 'Send this message out of the boundary to that session',
    allowLabel: 'Send',
    busy: 'Sending…',
  };
}

/** Head icon/title, footer note, warning state, and button copy for an approval card; `opened`,
 *  whether the box opened the link it asks you to open (`useLinkAsk`); `deviceName`, the linked
 *  Mac's name when the session isn't on this Mac. */
function approvalCopy(pending: Pending, s: Session, opened: boolean, deviceName?: string): {
  icon: 'terminal' | 'clock' | 'alert' | 'arrow-up-right' | 'message-circle' | 'list-check' | 'lock' | 'link';
  head: string | null;
  prose: boolean;
  says: string | null;
  warn: boolean;
  denies: string;
  allows: string;
  allowLabel: string;
  denyLabel?: string;
  alwaysLabel: string;
  allowIcon: 'check' | 'send' | 'external';
  busy: string;
} {
  const onDevice = shortOf(s.key) ? (deviceName ?? 'its device') : undefined;
  if (pending.link) {
    return {
      icon: 'link',
      head: null,
      prose: false,
      says: opened ? 'Continue once you’re done there: its agent tries again' : 'Open it to sign in there, then continue here',
      warn: false,
      denies: 'Tell it no, and it carries on without it',
      allows: opened ? 'Tell its agent you’ve been to the link, so it tries again' : 'Open the link in your browser',
      allowLabel: opened ? 'Continue' : 'Open link',
      alwaysLabel: 'Always',
      allowIcon: opened ? 'check' : 'external',
      busy: 'Answering…',
    };
  }
  if (pending.terminal) {
    const run = pending.terminal;
    return {
      icon: 'terminal',
      head: onDevice ? `Run in ${onDevice}’s terminal` : 'Run in your terminal',
      prose: false,
      says: onDevice
        ? `On ${onDevice}, in a new ${run.app} tab in ${run.cwd}, as you, outside any sandbox`
        : `In a new ${run.app} tab in ${run.cwd}, as you, outside any sandbox`,
      warn: false,
      denies: 'Tell it no, or write below what to do instead',
      allows: 'Run it: what it prints goes back to its agent',
      allowLabel: 'Allow',
      alwaysLabel: 'Always',
      allowIcon: 'check',
      busy: 'Answering…',
    };
  }
  if (pending.schedule) return scheduleAskCopy(pending.schedule, onDevice);
  if (pending.moveTo) {
    const mv = pending.moveTo;
    const how = mv.native ? 'Carries the conversation over.' : `Hands off to ${mv.harness} with a brief and transcript.`;
    return {
      icon: mv.escalates ? 'alert' : 'arrow-up-right',
      head: null,
      prose: true,
      says: mv.escalates
        ? `${mv.account} skips permission prompts (this session doesn’t). ${how}`
        : mv.native
          ? `Carries the full conversation over to ${mv.account}`
          : `Hands off to ${mv.account} (${mv.harness}) with a brief and full transcript`,
      warn: !!mv.escalates,
      denies: 'Stay on this account, or write below what to do instead',
      allows: `Move this session to ${mv.account}`,
      allowLabel: 'Move',
      alwaysLabel: 'Always',
      allowIcon: 'check',
      busy: 'Answering…',
    };
  }
  if (pending.read) {
    return {
      icon: 'lock',
      head: null,
      prose: false,
      says: `It’s in the boundary ${pending.read.group}, which this session isn’t in. Allow lets this session read it from now on.`,
      warn: false,
      denies: 'Keep it in the boundary: its agent is told no, or write below what to do instead',
      allows: 'Let this session read that session’s conversation, from now on',
      allowLabel: 'Allow',
      alwaysLabel: 'Always',
      allowIcon: 'check',
      busy: 'Answering…',
    };
  }
  if (pending.leaves) return leavesCopy(pending.leaves);
  if (pending.wake) {
    const w = pending.wake;
    const live = s.live;
    return {
      icon: w.escalates ? 'alert' : 'message-circle',
      head: null,
      prose: true,
      says: w.escalates
        ? live
          ? 'This session skips permission prompts (its sender doesn’t). Deliver to send as that session’s message.'
          : `This session skips permission prompts (its sender doesn’t). Resumes ${w.place} with this message.`
        : live
          ? 'It’s running again. Deliver to send as that session’s message.'
          : `It isn’t running. Resumes ${w.place} with this message.`,
      warn: !!w.escalates,
      denies: 'Drop it: its sender is told it was declined, or write below to reply yourself',
      allows: live ? 'Deliver this message to the session as that session’s words' : `Resume this session ${w.place} and send this message as that session’s words`,
      allowLabel: live ? 'Deliver' : 'Resume & send',
      alwaysLabel: 'Always',
      allowIcon: live ? 'check' : 'send',
      busy: live ? 'Answering…' : 'Resuming…',
    };
  }
  if (pending.plan) {
    return {
      icon: 'list-check',
      head: 'Plan',
      prose: true,
      says: pending.noOnce ? (pending.always ? 'Its agent allows calls like this only from now on' : 'Its agent offers no way to allow this') : null,
      warn: false,
      denies: 'Keep it planning, or write below what to change',
      allows: 'Approve the plan',
      allowLabel: 'Allow',
      alwaysLabel: 'Always',
      allowIcon: 'check',
      busy: 'Answering…',
    };
  }
  if (pending.message) {
    return {
      icon: 'message-circle',
      head: null,
      prose: true,
      says: null,
      warn: false,
      denies: 'Drop it: its sender is told it was declined',
      allows: 'Give it to the session as that session’s message',
      allowLabel: 'Deliver',
      alwaysLabel: 'Always deliver',
      allowIcon: 'check',
      busy: 'Answering…',
    };
  }
  return {
    icon: 'alert',
    head: null,
    prose: false,
    says: pending.noOnce ? (pending.always ? 'Its agent allows calls like this only from now on' : 'Its agent offers no way to allow this') : null,
    warn: false,
    denies: s.hosted || pending.noOnce ? 'Tell it no, and it carries on' : 'Stop the turn, or write below what to do instead',
    allows: 'Allow this call once',
    allowLabel: 'Allow',
    alwaysLabel: 'Always',
    allowIcon: 'check',
    busy: 'Answering…',
  };
}

/** A hosted MCP call can carry its own description alongside the code. Only unwrap it
 *  when the tool agrees with the card and we can show every argument. */
function codeRequest(label: string, input: string) {
  if (!label.includes(': ') || !input.startsWith('{')) return null;
  let call: { server?: unknown; tool?: unknown; arguments?: Record<string, unknown> };
  try {
    call = JSON.parse(input);
  } catch {
    return null;
  }
  const { server, tool, arguments: args } = call;
  if (typeof server !== 'string' || typeof tool !== 'string' || label !== `${server}: ${tool}` || Object.keys(call).length !== 3) return null;
  if (!args || typeof args.code !== 'string' || !args.code.trim() || typeof args.title !== 'string' || !args.title.trim()) return null;
  if (Object.keys(args).some((key) => !['code', 'title', 'timeout_ms'].includes(key))) return null;
  const timeout = args.timeout_ms;
  if (timeout !== undefined && (typeof timeout !== 'number' || !Number.isSafeInteger(timeout))) return null;
  return { title: args.title.trim(), code: args.code, timeout };
}

/** The same request to read whether you answer it here or in another window. Showing the
 *  original JSON changes only what you see and copy, never the call being answered. */
function ApprovalRequest({ pending, session, icon, head, prose }: {
  pending: Pending;
  session: Session;
  icon: string;
  head?: string | null;
  prose?: boolean;
}) {
  const [raw, setRaw] = useState(false);
  const input = pending.input !== pending.label ? pending.input : null;
  const there = pending.leaves?.there;
  const call = session.hosted && !head && !prose && input ? codeRequest(pending.label, input) : null;
  return (
    <>
      <div className="ca-approval-head">
        <Icon name={icon} size={14} />
        {head ? (
          <span>{head}</span>
        ) : call ? (
          <span className="ca-approval-label is-code">
            <bdi>{call.title}</bdi>{' '}
            <span className="ca-approval-tool">{pending.label}{call.timeout !== undefined && ` · ${call.timeout} ms timeout`}</span>
          </span>
        ) : (
          <span className="ca-approval-label">
            <PendingLabel pending={pending} session={session} />
          </span>
        )}
        {call && (
          <Button variant="ghost" size="sm" onClick={() => setRaw(!raw)}>
            {raw ? 'Show code' : 'Show JSON'}
          </Button>
        )}
      </div>
      {pending.schedule ? (
        <>
          <ScheduleAskLine ask={pending.schedule} />
          <ScheduleCommands ask={pending.schedule} />
        </>
      ) : there ? (
        <LetOutThere there={there} text={pending.input ?? ''} from={shortOf(session.key)} />
      ) : input && (prose ? (
        <Plan session={session} text={input} runnable={!!pending.plan} />
      ) : (
        <CodeBlock key={raw ? 'raw' : 'input'} text={call && !raw ? call.code : input} className="ca-approval-input" />
      ))}
    </>
  );
}

/** What a request says it is. A held message's names the session it's from, in quotes, as a link
 *  to that session where the engine knows its key, as the conversation names another session's
 *  message once it's delivered (SessionThread.tsx `PeerLabel`): a key on the Mac `session` runs
 *  on (`ImagesFrom`), which may be another of yours. */
function PendingLabel({ pending, session }: { pending: Pending; session: Session }) {
  const quote = pending.label.indexOf('“');
  // The session a held message is from, or the one across a boundary group from this one.
  const named = pending.fromKey ?? pending.read?.key ?? pending.leaves?.key;
  if (!named || quote < 0) return <Rich text={pending.label} now={0} />;
  const close = pending.label.indexOf('”', quote + 1);
  const end = close >= 0 ? close + 1 : pending.label.length;
  const name = pending.label.slice(quote, end);
  const tail = pending.label.slice(end);
  return (
    <ImagesFrom.Provider value={shortOf(session.key)}>
      {pending.label.slice(0, quote)}
      <SessionLink name={named} unknown={name}>
        {name}
      </SessionLink>
      {tail}
    </ImagesFrom.Provider>
  );
}

/** A plan or a held message to read before answering, as the session's conversation shows its
 *  replies: the files it names are on the session's device (`ImagesFrom`), so one on another
 *  device's doesn't open here. Only the session's own plan or form prose (`runnable`) inherits
 *  `RunContext`: unapproved peer messages, wakes, and boundary-crossing drafts keep Copy alone. */
function Plan({ session, text, runnable = false }: { session: Session; text: string; runnable?: boolean }) {
  const md = (
    <ImagesFrom.Provider value={shortOf(session.key)}>
      <Markdown text={text} className="ca-approval-plan" />
    </ImagesFrom.Provider>
  );
  return runnable ? md : <RunContext.Provider value={null}>{md}</RunContext.Provider>;
}

/** A box of questions minimized: the question showing, on one line, which shows the box again
 *  when clicked. */
function FoldedQuestions({ question, more, held = 0, onFold }: { question: string; more: number; held?: number; onFold: (on: boolean) => void }) {
  return (
    <div className="ca-approval-head">
      <button type="button" className="ca-approval-folded" title={plainOf(question)} onClick={() => onFold(false)}>
        <span className="ca-approval-folded-text">
          <MarkdownLine text={question} />
        </span>
        {more > 0 && <span className="ca-approval-folded-more">+{more} more</span>}
        {held > 0 && <span className="ca-approval-folded-more">{held} held</span>}
      </button>
      <FoldQuestions folded onFold={onFold} />
    </div>
  );
}

interface QuestionsProps {
  session: Session;
  questions: Question[];
  held: HeldMessage[];
  onUseHeld?: (heldId: string, e?: Pick<MouseEvent, 'metaKey' | 'ctrlKey'>) => void;
  onDiscardHeld: (heldId: string) => void;
  /** ⌘⏎ answers, where the keyboard is the way in (the waiting window). */
  keys?: boolean;
  advance?: QueueAdvance;
  busy: boolean;
  note: { text: string; error: boolean } | null;
  /** Where your picks and words are kept as you go (drafts.ts `AnswersDraft`), and the call
   *  they're for. */
  draft: string;
  call: string;
  /** Answers given before that didn't go: the box starts with their picks and words. */
  given?: Answers;
  /** Your picks; `on` advances the queue (⌘⏎, ⌘-click, or plain click in dedicated queue
   *  surfaces). */
  onAnswer: (answers: Answers, on: boolean) => void;
  onDecline: (on: boolean) => void;
  /** It's its harness asking whether to keep its worktree as it exits (`Pending.exiting`): its
   *  choices are all it takes, and declining calls the exit off. */
  exiting?: boolean;
  /** It's a dialog of its harness's own, read off its terminal (`Pending.dialog`): its choices
   *  are all it takes, and declining presses Escape there. */
  dialog?: boolean;
  /** It's a form its agent asks a session Codealong runs to fill in (acp/forms.rs), with what it
   *  says it wants (`Pending.input`) where that's more than its questions say: declining it
   *  tells its agent, which goes on. */
  form?: { says?: string | null; session: Session };
  /** Choices another session picked for them (`Suggestions.picks`), picked here until you pick
   *  otherwise, so one click on Answer answers with them. */
  suggested?: Suggestions | null;
  onDismissSuggested?: () => void;
  /** Minimized to its head, keeping your picks and words for when it shows again. */
  folded: boolean;
  onFold: (on: boolean) => void;
}

/** Questions a session asks you (Claude Code's AskUserQuestion), answered as `QuestionSteps`
 *  has you answer them; your picks go back as its answer. */
function Questions({ session, questions, held, onUseHeld, onDiscardHeld, draft, call, keys, advance, busy, note, given, onAnswer, onDecline, exiting = false, dialog = false, form, suggested, onDismissSuggested, folded, onFold }: QuestionsProps) {
  // Your picks and words as you left them, in this window or another, on the question you were
  // on. Kept as they change, they're as new as an answer that didn't go or newer, which has them
  // only where nothing was kept (storage turned down, or the suggested picks sent untouched).
  const [kept] = useState(() => readAnswers(readDraft(draft), call));
  const offered = (q: Question): string[] => (suggested?.picks?.[q.question] ?? []).filter((l) => q.options.some((o) => o.label === l));
  const p = useQuestionPicks(
    questions,
    () => (kept ? { picks: stillOffered(questions, kept.picks), own: kept.own, at: kept.at } : { ...givenBack(questions, given), at: 0 }),
    offered,
    (next) => writeAnswersDraft(draft, call, next),
  );
  const { at } = p;
  const suggesting = !!suggested && questions.some((q) => offered(q).length > 0);
  // The note the picks came with, opened from their sparkle.
  const pickNote = useNoteOpen(suggested);
  useQuestionDraftSync(draft, call, questions, p);
  // Where Next goes, while another question has no answer; with none, the button answers.
  const { answers, ready, missing, next, go } = p;
  const answerRef = useRef((_on: boolean) => {});
  answerRef.current = (on) => {
    // Minimized, ⌘⏎ shows the questions again rather than answer what you can't see.
    if (folded) onFold(false);
    // ⌘⏎ does what the button does: on to the next question while one has no answer.
    else if (next !== null) go(next);
    else if (ready && !busy) onAnswer(answers, on);
  };
  useEffect(() => {
    if (!keys) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || !chordPressed(REPLY_CHORDS.send, e) || dialogUp()) return;
      // Not from words being written elsewhere (the message box below): that's a message, and
      // answering would send whatever was left half typed here instead. An answer box of its own
      // takes ⌘⏎ before it gets here.
      if (editingText(e.target)) return;
      e.preventDefault();
      answerRef.current(true);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [keys]);
  const q = questions[at];
  if (folded)
    return (
      <QuestionsCard owner={session.key} card={call} folded>
        <FoldedQuestions question={q.question} more={questions.length - 1} held={held.length} onFold={onFold} />
      </QuestionsCard>
    );
  // The foot is its buttons, and what's happening or went wrong: what Decline does is on it.
  return (
    <QuestionsCard owner={session.key} card={call}>
      {form?.says && <Plan session={form.session} text={form.says} runnable />}
      {/* A question's words are Markdown: the files they name are on the session's device. */}
      <ImagesFrom.Provider value={shortOf(session.key)}>
        <QuestionSteps
          questions={questions}
          picks={p}
          busy={busy}
          choicesOnly={exiting || dialog}
          suggested={suggested}
          tools={
            <>
              {suggesting && suggested && onDismissSuggested && <SuggestedPicks suggestions={suggested} note={pickNote} onDismiss={onDismissSuggested} />}
              <FoldQuestions folded={false} onFold={onFold} />
            </>
          }
          onAnswer={() => answerRef.current(true)}
        />
      </ImagesFrom.Provider>
      {suggesting && <SuggestionNote suggestions={suggested} note={pickNote} />}
      <HeldMessages session={session} held={held} busy={busy} onUseAsAnswer={onUseHeld} useAsAnswerTitle={advanceClickHint('Answer the question with this message and clear it from the queue', advance, true)} onDiscard={onDiscardHeld} />
      <div className="ca-composer-foot">
        <span className={cx('ca-composer-note', note?.error && 'is-error')}>{busy ? 'Answering…' : note?.text}</span>
        <Button
          size="sm"
          disabled={busy}
          onClick={(e) => onDecline(clickAdvances(advance, e, false))}
          title={advanceClickHint(
            exiting ? 'Call the exit off: it stays open at its prompt, as Escape in its terminal does' : dialog ? 'Pick one, as you would in its terminal. Cancel presses Escape there.' : form ? 'Don’t answer: its agent is told and goes on, or write below to say something else' : 'Stop the turn without an answer, or write below to say something else',
            advance,
            false,
          )}
        >
          {exiting || dialog ? 'Cancel' : 'Decline'}
        </Button>
        {next !== null ? (
          <Button variant="primary" size="sm" kbd={keys ? ['⌘', '⏎'] : undefined} disabled={busy} onClick={() => go(next)}>
            Next
          </Button>
        ) : (
          <Button
            variant="primary"
            size="sm"
            icon="check"
            kbd={keys ? ['⌘', '⏎'] : undefined}
            disabled={busy || !ready}
            title={missing.length ? `Answer ${missing.map((q) => `“${q.header || q.question}”`).join(', ')} first: the form needs it` : advanceClickHint(undefined, advance, true)}
            onClick={(e) => answerRef.current(clickAdvances(advance, e, true))}
          >
            Answer
          </Button>
        )}
      </div>
    </QuestionsCard>
  );
}
