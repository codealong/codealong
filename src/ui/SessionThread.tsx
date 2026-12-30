// A session's conversation in its panel: your prompts, the agent's replies, and the tools it ran
// with what they gave back, read from the session's own record a page at a time (transcript.rs).
// It opens at the newest and loads older pages as you scroll up, holding your place; new steps
// come in at the bottom as the session goes on, and the view follows them while you're at the end,
// stopping as soon as you scroll up, however little.
// One on another of your devices stays as it was read while nothing reaches that (`away`), or as
// this Mac kept its last page (peers/kept.rs), else as its last words, with a line at its end that
// says so (AwayLine.tsx); it's read on from there once the device is back.
// When a message was said shows under the last of a run of them, not each one, at its right,
// with what's said of it (Writing, Taken back): your prompt, then the agent's reply, whose earlier
// messages (between its tool calls) go without. A run ends where the speaker changes, at a note,
// or at a pause (`headingsOf`); the one going on says when under its latest message, or the calls
// after it. Who said it
// is said ahead of a run's first message, for a screen reader. A message
// neither yours nor the agent's is a card (MessageCard.tsx): Codealong's says in a line what it
// comes to, which opens to the whole; another session's says who it's from and shows its first
// lines, a long one cut until it's opened; a file or an image it was sent with shows as in a
// prompt of yours (Markdown.tsx). So is the prompt the session was started with where Codealong or
// another session's agent wrote it (briefs.ts), though the record has it as yours. A right-click on
// a message copies it as it was written, markdown and all, or what you'd selected in it; in a
// card the session's own menu follows.
//
// A tool call is a line; click it for its input and output. A call that read or changed a file
// names it in its line, and a click on the name opens it as a double-click in the Finder would,
// a right-click on the line offering your editor, the Finder and its path too. A run of calls folds into one line
// saying what they did (callLine.ts), right under what the agent said it was doing. Questions it asks you (Claude Code's AskUserQuestion) open
// as questions with their choices rather than the call's input, marked with your picks once
// they're answered, and stay out of a fold: what you answer steers the work as a prompt does, so
// your answers show where you gave them as a message of yours, each by its question's header,
// heading the agent's reply again after them. A call that made a page on the web (an artifact
// Claude Code published) says so under its line, as a link to it, and stays out of a fold; web links in a tool's output open
// too. A call that presented files (`codealong present`, Claude Code's SendUserFile) shows them in
// its line's place, a card with what it said of them (SentFiles.tsx), and stays out of a fold too.
//
// A prompt of yours shows as you typed it, its Markdown drawn as a reply's is (Markdown.tsx
// `written`: its line breaks and indentation stay), and its images in place, whichever way they went: sent from Codealong,
// pasted into the session's terminal, or attached in its harness's app. The engine keeps the
// ones a record holds with Codealong's own and writes each as text refers to a kept image
// (transcript.rs), so they show as an image in a todo's description does; a click opens one.
// One sent about an artifact, looking at it in the Claude app or as a comment sent from its
// thread, says which under it, as a page a call made does, with where in it you were or the part
// the comment is on; a comment shows as the comment, without what the app wrapped it in for the
// agent (claude/conversation.rs `artifact_about`).
//
// While its agent works, a line at the end says so, with a word for what it's up to and, now and
// then in the main window, a tip on its right (Working.tsx).
//
// A message you sent shows at the end as it goes (ahead.ts): sending, then sent, until the
// session's record has it and it shows from there. One that went but that the session shows no
// sign of taking, well after, says so, with a way to open the session and look.
//
// A prompt the session took back before its agent saw it (Claude Code does when a turn is
// stopped before any reply, claude/conversation.rs) stays in view, faint, saying so. Claude Code puts it back
// in its own input box, and the latest one goes back in the box below too, once.
//
// ⌘⇧↑ and ⌘⇧↓ bring your previous or next prompt to the top of the view, as Ghostty and iTerm2
// jump between prompts, from the box below too; ⌘↑ and ⌘↓ do it (Terminal's keys) while the
// cursor isn't in a text box, where they go to its start or end. Up past what's been read reads
// earlier pages until it finds one. The prompt behind what's in view, once it's gone off the top,
// stays pinned there, two lines of it (more on hover), so what you asked stays in mind while you
// read what came of it; a click brings the whole of it up. A long turn can write more than a page,
// so when the first page doesn't start with a prompt, the pages before it are read (and kept for
// scrolling up) until one does: it's pinned from the start.
//
// A copy that holds only part of its conversation (Claude Code writes one from the last
// compaction on: a background job resumed, a fork, a move) reads on back, past the compaction it
// starts at, into the session it was copied from (transcript.rs `EARLIER`), as one record: what
// was said before the copy stays in view. What's done to a message by its place in this
// session's record, Fork from here and Rewind, isn't offered on what's read there (`earlier`).
//
// ⌘F finds words in it as in the rest of the window (WindowFind.tsx, ThreadFind.tsx): what
// `FIND_IN` names is what's searched, the whole conversation's pages read for it, and a run of
// calls opens to show the ones it finds.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode, type RefObject } from 'react';
import { claimedIn, delivered, startsNewTurn } from '../ahead';
import { briefOf } from '../briefs';
import { earlierWords, type Away } from '../away';
import { onHostedStream, perfMark, sessionNewer, sessionPage, sessionStream } from '../api';
import { putBack } from '../drafts';
import { snippet } from '../todos';
import type { DeviceTag, Question, Session, TranscriptItem, TranscriptPage } from '../types';
import { saidToYou, type ToYou } from '../botConversation';
import type { MenuAction, MenuSpec } from '../contextMenu';
import { rewindTitle } from './EditFrom';
import { PicturesOf } from './LocalImage';
import { FollowUpContext } from './Markdown';
import { AwayLine, LastWords, useCutOff } from './AwayLine';
import { BlockedNote } from './BlockedNote';
import { GROWS_ITSELF, ThreadGrows } from './SentFiles';
import { Button, cx, Icon, Rich } from './primitives';
import { needOf } from '../lanes';
import { showsCall, useShownCall } from '../questionsBox';
import { RunContext, type RunPlace } from './RunButton';
import { useReloads } from '../reload';
import { errorText } from '../report';
import { clearNotice, failedNotice, reportNotice } from '../notices';
import { useLatest } from '../latest';
import { inRecord } from '../inRecord';
import { useRecordGrew } from '../useRecordGrew';
import { keptThread, NOTHING_KEPT, onto, threadId, useKeepThread } from '../keptThreads';
import { LiveReply, recordedOf, recordHas, turnOf } from '../liveReply';
import { scaleOf } from '../zoom';
import { useThreadFind, type FindAsk } from './ThreadFind';
import { Reading } from './Tip';
import { goToEnd, stillAt } from './slide';
import { SessionActivity } from './Working';
import { held, keysIn } from '../platform';
import { asCue, saysNothing, toldIn, withCalls } from '../listening';
import { foldQuietRuns, isScheduleStart } from '../orchestrators';
import { Told } from './Listening';
import { isCarded, sentBy } from './MessageCard';
import { QueuedMessagesList, useQueuedMessages } from './QueuedMessages';
import { useToolDisplay } from '../toolDisplay';
import { feetOf, foldTurns, hasAnswers, itemKey as keyOf, rowKey, rowsOf, type ThreadRow } from '../turnFolds';
import type { ThreadNote } from '../sessionComments';
import { flash, queuedKey, questionsLine, RowsAndNotes, Said, SentCard, ThreadToolOutput, ToolLine, ToolRun, TurnFoldView, sentKey, sentRow, useSaidKey, useToolOutputLoader, WithWhen, Writing, YourPrompt, type CallState } from './ThreadRows';

export { questionsLine, rowsOf, YourPrompt };

/** Loads the page before once you're this close to the top. */
const NEAR_TOP = 240;
/** Pages read back past the first, looking for the prompt behind it, before giving up. */
const LOOK_BACK = 16;
/** A message this long after the step before it heads itself again, though the same speaker said
 *  the one before: the agent woken by a background job's report long after it went quiet. */
const PAUSE = 10 * 60_000;
/** The record's words when a live reply showing the same is still to come. */
const NOTHING_RECORDED: readonly string[] = [];

/** The reads of what's new after a read's first page, of the session `key` (`askNewer`): the
 *  latest asked for, and the latest of them to land and be taken in, by their place in
 *  `readsAsked`. */
interface NewerReads {
  key: string;
  ready: boolean;
  asked: number;
  landed: number;
}
const newerReads = (key: string): NewerReads => ({ key, ready: false, asked: 0, landed: 0 });

/** How far behind its session a conversation was as it read these new steps, for the perf log. */
function noteRead(items: TranscriptItem[]): void {
  const written = Math.max(...items.map((it) => it.at));
  if (written > 0) perfMark(`read: ${items.length} new, the last ${Date.now() - written} ms after it was written`);
}

/** What ⌘F searches: your prompts, the replies (another session's message among them, which
 *  reads as one), what Codealong sent by itself (its card opens while the find is in it), notes, the calls' lines, a call's input and output once it's open, the commands
 *  you ran with what they printed, the page a call made, and the files a call sent you, by what
 *  it said of them and their names. Of your answers to questions, what you answered: a question's
 *  header beside it would run into it. */
const FIND_IN = '.ca-thread-you:not(.ca-thread-answers), .ca-thread-brief, .ca-thread-error, .ca-thread-answer, .ca-thread-agent, .ca-thread-codealong, .ca-thread-note, .ca-thread-toollabel, .ca-thread-tooldetail, .ca-thread-ran, .ca-thread-madetitle, .ca-present-caption, .ca-present .ca-midcut, .ca-present .ca-fileline-name, .ca-foldercard-name';

/** Who spoke last, and when the last step was (0 when its record didn't say). */
export interface Speaker {
  kind: 'you' | 'agent' | 'codealong' | 'peer' | null;
  at: number;
}

/** Whether a message heads itself, after `last`: where the speaker changes, or after a pause. */
/** How a call shows (`CallState`). The last call with no answer yet (`pending`) is what's running
 *  while the session works, and what it waits on you for while it waits on a call. A session whose
 *  turn ended on a reply asking you something waits on no call: one its reply ends on has no
 *  result, as when a move took the conversation on without it, and says so rather than wait. */
export function callState(it: TranscriptItem, pending: string | null, s: Pick<Session, 'status' | 'need' | 'stalledSince' | 'asks'>): CallState {
  if (keyOf(it) !== pending) return 'done';
  if (s.status === 'working') return 'running';
  if (s.status !== 'needs') return 'done';
  return needOf(s) === 'reply' ? 'unrun' : 'asks';
}

export function heads(last: Speaker, kind: 'you' | 'agent' | 'codealong' | 'peer', at: number): boolean {
  return kind !== last.kind || (at > 0 && last.at > 0 && at - last.at >= PAUSE);
}

/** What a prompt of yours shows when pinned at the top of the conversation: a command you ran
 *  shows as `! <cmd>` even when `text` preserves the full terminal report for CLI and handoff
 *  consumers; an image-only prompt says `Image`. */
const pinText = (it: Pick<TranscriptItem, 'text' | 'input'>) => snippet(it.input != null ? `! ${it.input}` : it.text, 1200) || 'Image';

/** Only a message in this record has a cursor the session can fork at. Starting
 *  over on the very first prompt needs its own draft until there's a turn to list.
 *  A prompt with an artifact link needs the original context restored when it's sent. */
export function messageFork(it: TranscriptItem, first: boolean, s: Session, fork?: SessionThreadProps['onFork']): MenuAction | undefined {
  if (!fork || it.earlier || it.withdrawn || it.input != null || !it.text.trim()) return;
  if (it.kind === 'you') {
    return { label: first || it.link ? 'Fork from here…' : 'Fork from here', run: () => fork(it, first) };
  }
  if (it.kind !== 'agent') return;
  if (!it.forkAfterTurn) return { label: 'Fork from here', run: () => fork(it, false) };
  // A copy through a whole turn needs the recorded item id. Older transcripts have none.
  if (!it.id) return;
  // A progress update belongs to a whole turn. A question can leave the turn
  // running while the session waits for you. The adapter checks again at fork time.
  const live = s.status === 'working' || (s.status === 'needs' && !s.asks);
  const since = Math.min(s.statusSince ?? s.lastPromptAt, s.lastPromptAt || Infinity);
  return { label: 'Fork after this turn', enabled: !live || (it.at > 0 && it.at < since), run: () => fork(it, false) };
}

/** Where each run of messages starts (`headed`: who said them, ahead of the first) and ends
 *  (`footed`: when, under the last), each with the time its message was said, who spoke last,
 *  for one streaming in after them, and the last message of the run going on at the end (`open`),
 *  whose time a reply streaming in that goes on with it takes over. A note between two messages (a message held for you to
 *  allow, the conversation compacted) starts afresh, and a prompt the session took back is a run
 *  of its own, to say so, as another session's message is, to say whose: the next may be
 *  another's. The agent's tool calls are its own, so they don't end its run; your answers to
 *  questions it asked you are yours, as a prompt is. The run still going at the end of the page
 *  says when under its latest message, until a later one goes on with it. A message its record
 *  gave no time (the replies in Cursor's command line transcript, whose prompts alone say when)
 *  says the last time said before it, when its turn began, and none when nothing above it on the
 *  page said one. */
export function headingsOf(items: TranscriptItem[]): { headed: Map<string, number>; footed: Map<string, number>; last: Speaker; open: string | null } {
  const headed = new Map<string, number>();
  const footed = new Map<string, number>();
  const last: Speaker = { kind: null, at: 0 };
  // The latest message of the run going on, and when it was said.
  let open: [string, number] | null = null;
  const close = () => {
    if (open) footed.set(...open);
    open = null;
  };
  for (const it of items) {
    const kind = hasAnswers(it) ? 'you' : it.kind;
    if (kind === 'you' || kind === 'agent' || kind === 'codealong' || kind === 'peer') {
      const at = it.at > 0 ? it.at : last.at;
      const alone = !!it.withdrawn || kind === 'peer';
      if (heads(last, kind, it.at) || alone) {
        close();
        headed.set(keyOf(it), at);
      }
      open = [keyOf(it), at];
      if (alone) close();
      // After one that's a run of its own, the next starts afresh, a prompt sent again too.
      last.kind = alone ? null : kind;
    } else if (kind === 'note') {
      close();
      last.kind = null;
    }
    if (it.at > 0) last.at = it.at;
  }
  // The run going on at the end, which a reply streaming in after it may go on with.
  const going: string | null = open ? open[0] : null;
  close();
  return { headed, footed, last, open: going };
}

type Scrolls = { scrollTop: number; scrollHeight: number; clientHeight: number };

/** How a view lands once what's read in has laid out: at its end, going on to it with what came in
 *  there, or as far from it as it was. */
type Anchor = { kind: 'end'; slides?: boolean } | { kind: 'keep'; fromEnd: number };
const keptAt = (el: Scrolls | null): Anchor => ({ kind: 'keep', fromEnd: el ? el.scrollHeight - el.scrollTop : 0 });

/** Whether what takes room at the end now slides in, given how the view is about to land: not where it
 *  has just opened there. */
const slidesNow = (landing: Anchor | null): boolean => landing?.kind !== 'end' || !!landing.slides;

/** How a view you scrolled as its record was read lands: where it is, with what's new below, or where
 *  what was kept has gone from above, as far from the end as it was. */
export const scrolledIn = (kept: readonly TranscriptItem[], now: readonly TranscriptItem[], el: Scrolls | null): Anchor | null => (now[0]?.cursor === kept[0]?.cursor ? null : keptAt(el));

/** Where a view that follows what comes in at its end was when its scroll was last heard, or it
 *  was put at the end, and how tall it and what it scrolls were then. */
export interface Heard {
  top: number;
  height: number;
  view: number;
}
/** Where the end of a view begins: the pixel above where its sizes say it is. At a zoom WebKit
 *  rounds scrollHeight and clientHeight to whole pixels and scrollTop not, so the view's real end
 *  is up to a pixel either side of that. */
const endOf = (el: Scrolls) => el.scrollHeight - el.clientHeight - 1;
/** Where the view is scrolled to, anywhere in its end being the same place: WebKit's scrollTop
 *  runs on past either end while a scroll bounces there (overscroll-behavior: contain keeps the
 *  bounce), and coming back from past the end isn't a scroll up. */
const topOf = (el: Scrolls) => Math.max(0, Math.min(el.scrollTop, endOf(el)));
export const heardOf = (el: Scrolls): Heard => ({ top: topOf(el), height: el.scrollHeight, view: el.clientHeight });

/** Whether the view has been scrolled up since it was `heard`, however little, above its end:
 *  you're reading back, and it stops following until you're back near the end. At a zoom a slow
 *  scroll moves less than a pixel at a time, so every step counts. Not the end coming up to meet
 *  the view, which only what was below growing shorter, or the view taller, does: with either a
 *  new size, it's a scroll up only while the view isn't at the end. */
export function scrolledUp(el: Scrolls, heard: Heard): boolean {
  const top = topOf(el);
  if (top >= heard.top) return false;
  return (el.scrollHeight === heard.height && el.clientHeight === heard.view) || top < endOf(el);
}

/** A read of the conversation that failed: when it was asked for, whether the session's machine
 *  has been seen away since, and whether it was read again since that machine was last away. */
export interface ReadFailed {
  at: number;
  away: boolean;
  tried: boolean;
}

/** Whether a conversation whose read failed is read again now, as the machine it's on comes and
 *  goes: once that machine is back, online after it was seen away, or heard from since the read
 *  was asked for (each feed from it moves `lastSeen`; a connection that comes back with nothing
 *  new sends none, and one can come back before the read that went with the old one fails). Once
 *  each time it comes back, so a record it can't read either isn't asked for again with every
 *  feed. Never for a session on this Mac (no `machine`). */
export function readAgain(failed: ReadFailed, machine: Pick<DeviceTag, 'online' | 'lastSeen'> | undefined): { failed: ReadFailed; again: boolean } {
  if (!machine) return { failed, again: false };
  if (!machine.online) return { failed: { ...failed, away: true, tried: false }, again: false };
  if (failed.tried || !(failed.away || (machine.lastSeen ?? 0) > failed.at)) return { failed, again: false };
  return { failed: { ...failed, away: false, tried: true }, again: true };
}

/** How many times a conversation's failed read (`failed`, the `failures`th) has been asked for
 *  again: as its machine comes back (`readAgain`); as it goes away with nothing shown, for the page
 *  this Mac kept, which the engine gives only then (peers/kept.rs); and with a reload. */
function useReadAgain(key: string, failed: RefObject<ReadFailed | null>, failures: number, shown: RefObject<boolean>, machine: DeviceTag | undefined, isAway: boolean, reloads: number): number {
  const [again, setAgain] = useState(0);
  // Where its machine stands, not its tag, which is another object with each board; and after
  // each failure, where it stood then.
  const online = machine && machine.online && !isAway;
  const seen = machine?.lastSeen ?? null;
  useEffect(() => {
    if (!failed.current) return;
    const next = readAgain(failed.current, online === undefined ? undefined : { online, lastSeen: seen });
    failed.current = next.failed;
    if (next.again) setAgain((n) => n + 1);
  }, [failed, failures, online, seen]);
  // The kept page is owed once as the machine goes, whether the read then under way fails before
  // the board says it's away or after. One opened while it's away was given what there is.
  const wasAway = useRef(isAway);
  const owed = useRef(false);
  useEffect(() => {
    owed.current = isAway && (owed.current || !wasAway.current);
    wasAway.current = isAway;
    // What failed as its connection went isn't news: the line at the end says why.
    if (isAway) clearNotice(`conversation:${key}`);
    if (!owed.current || !failed.current || shown.current) return;
    owed.current = false;
    setAgain((n) => n + 1);
  }, [key, failed, failures, shown, isAway]);
  // A reload (reload.ts) reads it again from the start when the last read failed, and otherwise
  // what's new since (`askNewer`), which leaves the view where it is.
  useEffect(() => {
    if (failed.current) setAgain((n) => n + 1);
  }, [failed, reloads]);
  return again;
}

interface SessionThreadProps {
  session: Session;
  now: number;
  /** Opens the session where it lives, to answer what it asks. */
  onOpen: () => void;
  /** Shown when the record can't be read (Antigravity, or a transcript that's gone). */
  fallback: ReactNode;
  /** The machine it's on, when that's another one (its lane's `device`): a read that failed while
   *  it was away is read again once it's back (`readAgain`). */
  machine?: DeviceTag;
  /** Why nothing reaches that machine now (away.ts), null while it can be reached: what was read
   *  stays, or its last page this Mac kept (peers/kept.rs), with a line under it that says so. */
  away?: Away | null;
  /** Once the first page is laid out, or the record couldn't be read: the peek shows then. */
  onLoaded?: () => void;
  /** The panel's reply area shows what the session waits on (Allow and Deny, or where to answer
   *  it), so the thread only marks the call and doesn't ask again. */
  answeredBelow?: boolean;
  /** Where its shell commands run, for a session on this Mac: its blocks get a Run button, which
   *  tells the session what they printed. */
  run?: RunPlace;
  /** Shows the menu a right-click on a message asks for, the window's way (SessionPanel.tsx
   *  `onThreadMenu`). Without it a message has none. */
  onMenu?: (items: MenuSpec) => void;
  /** What the find bar opens on: the words a search found it by in what was said
   *  (ThreadFind.tsx `asked`). */
  find?: FindAsk | null;
  /** The agent's words that went to you elsewhere, as they are in the record: a bot's replies in its
   *  conversation (BotConversation.tsx `useBotPanel`), each drawn with an edge that says so. */
  toYou?: ToYou;
  /** While its agent works, a tip comes on the right of the line that says so now and then (Working.tsx). */
  tips?: boolean;
  /** A fork before your prompt, or through the agent's reply. */
  onFork?: (message: TranscriptItem, first: boolean) => void;
  /** Rewind to this question… on your answers to questions (EditFrom.tsx `RewindDialog`).
   *  `answered` is the result of the call that asked `questions`. Not where
   *  the call isn't on a page read yet, whose questions the dialog would have none of. */
  onRewind?: (answered: TranscriptItem, questions: Question[]) => void;
  /** What a project team said about it (TeammateSession.tsx), each among what's drawn where its
   *  time falls (sessionComments.ts `placeNotes`). */
  notes?: readonly ThreadNote[];
  /** Who its prompts are from, as a screen reader says them: You, or a teammate's name for theirs. */
  you?: string;
}

const NO_NOTES: readonly ThreadNote[] = [];

export function SessionThread({ session: s, now, onOpen, fallback, machine, away = null, onLoaded, answeredBelow, run, onMenu, find, toYou, tips = false, onFork, onRewind, notes = NO_NOTES, you = 'You' }: SessionThreadProps) {
  // As this window last showed it (keptThreads.ts), until the first page read now takes its place.
  const record = threadId(s);
  const [kept] = useState(() => keptThread(record));
  const [recordItems, setItems] = useState<TranscriptItem[]>(kept.items);
  // What you said on a call is yours, though Codealong's message carried it (listening.ts).
  const items = useMemo(() => withCalls(recordItems), [recordItems]);
  // Whether a read has something on screen to keep while it's on its way, or once it fails.
  const shown = useLatest(items.length > 0);
  const [before, setBefore] = useState<number | null>(kept.before);
  // Where pages further back are read from: none while its machine, which has them, is away.
  const { isAway, awayNow, cut } = useCutOff(away);
  const more = isAway ? null : before;
  // `before` as soon as it's set, for laying out pages that must begin where the last ones did.
  const shownBefore = useRef<number | null>(null);
  const placeBefore = useCallback((at: number | null) => {
    shownBefore.current = at;
    setBefore(at);
  }, []);
  // Why the last read failed: shown in the conversation's place when there's nothing else to show.
  const [error, setError] = useState<{ why: string; away: boolean } | null>(null);
  // That read, while no read since has worked, how many have failed, and the reads asked again
  // for it (`readAgain`).
  const failed = useRef<ReadFailed | null>(null);
  const [failures, setFailures] = useState(0);
  const reloads = useReloads();
  const again = useReadAgain(s.key, failed, failures, shown, machine, isAway, reloads);
  const [loaded, setLoaded] = useState(kept.items.length > 0);
  const after = useRef(0);
  const loading = useRef(false);
  const scroller = useRef<HTMLDivElement>(null);
  // How the view should land after the next render: at the end, or where it was from the end.
  const anchor = useRef<Anchor | null>({ kind: 'end' });
  const atEnd = useRef(true);
  // Where the view was last put at the end. While it hasn't moved from there you're at the end,
  // whatever has taken room below since: a prompt's image can lay out, and the scroll that put
  // the view there be heard, before the image's load is.
  const endAt = useRef<number | null>(null);
  const heard = useRef<Heard>({ top: 0, height: 0, view: 0 });
  // The prompt pinned over it goes by where the rows are once they rest.
  const pinNow = useRef(() => {});
  /** Puts the view at its end, with `slides` as a scroll there would (slide.ts). */
  const toEnd = useCallback((el: HTMLElement, slides = false) => {
    goToEnd(el, slides, () => pinNow.current());
    endAt.current = el.scrollTop;
    atEnd.current = true;
    heard.current = heardOf(el);
  }, []);
  /** Whether what comes in brings the view to the end: it's there, and hasn't been scrolled up
   *  since, by a scroll made just now that the view hasn't heard yet either. */
  const follows = useCallback(() => {
    const el = scroller.current;
    if (el && scrolledUp(el, heard.current)) {
      atEnd.current = false;
      endAt.current = null;
    }
    return atEnd.current;
  }, []);

  // The prompt the keys last brought up, and how far down the view it sat: the next key goes on
  // from it while it's still there, and from the top of the view once you've scrolled.
  const jumped = useRef<{ key: string; offset: number } | null>(null);
  // Up past the pages read so far, for the prompt before (null) or for one of them: the next page
  // is searched as it lands.
  const seeking = useRef<{ key: string | null } | null>(null);
  // Your prompt behind what's in view, once it's gone off the top.
  const [pinned, setPinned] = useState<{ key: string; text: string } | null>(null);
  // The prompt before the pages read, when the first doesn't start with one, and the pages read
  // looking for it, by where each ends: scrolling up takes them from here.
  const [earlier, setEarlier] = useState<TranscriptItem | null>(null);
  const readAhead = useRef(new Map<number, Promise<TranscriptPage>>());
  const pageAt = useCallback((key: string, at: number) => {
    const kept = readAhead.current;
    let p = kept.get(at);
    if (!p) {
      p = sessionPage(key, at);
      kept.set(at, p);
      p.catch(() => kept.delete(at));
    }
    return p;
  }, []);

  // The reply a session is writing before its record has it, from a session Codealong runs or a
  // Claude Code session whose plugin hands its replies over (`[sessions] live_replies`,
  // claude/live.rs): shown at the end until the record catches up. Asked again as the session
  // goes on (`sessionNewer` below), since the engine drops a message once its record has it, and
  // a session on another device pushes no batches here. A question waiting on you keeps what
  // came with it in view.
  // It's held in a `LiveReply` and drawn by `Writing` alone, at most once a frame, so a reply
  // coming in a chunk at a time doesn't render the conversation again with each one.
  const [reply] = useState(() => new LiveReply());
  const askStream = useCallback(
    (key: string, live: () => boolean) => {
      sessionStream(key)
        .then((st) => live() && reply.put(st, false))
        // Only the reply ahead of its record: the record shows it once it's written.
        .catch(() => {});
    },
    [reply],
  );
  useEffect(() => {
    reply.onFollow = () => {
      if (follows()) anchor.current = { kind: 'end' };
    };
    return () => {
      reply.onFollow = null;
    };
  }, [reply, follows]);
  useEffect(() => {
    reply.clear();
    let live = true;
    askStream(s.key, () => live);
    const off = onHostedStream((st) => {
      if (st.key === s.key) reply.put(st, true);
    });
    return () => {
      live = false;
      off();
    };
  }, [s.key, askStream, reply]);
  const active = s.status === 'working' || s.status === 'needs';

  // Each read from the start: cursors are places in one record, and a job that went on from
  // another session's conversation writes its own at its next prompt, so the view reads from
  // the start again then, and pages still coming from the last read are dropped. What's on
  // screen stays until the new read's first page takes its place, and stays when that read fails,
  // which a notice says, as one for what's new does: a machine away for a moment doesn't empty
  // the conversation. A read that failed while its machine was away is read again once it's back
  // (`again`, `readAgain`).
  const reading = useRef(0);
  // The read asked for last, and the one whose first page is in, which `after` and `before` are
  // places in. Until they're the same, what shows is an earlier read's, perhaps of another
  // record: it isn't paged back further or searched, and nothing new is read after it.
  const [asked, setAsked] = useState(1);
  const [landed, setLanded] = useState(0);
  const current = landed === asked;
  const title = useLatest(s.title);
  // Whether the session's first prompt isn't one of yours to go back to: a schedule's that opened an
  // orchestrator, or a brief (briefs.ts).
  const openedFor = useLatest((it: TranscriptItem) => (!!s.orchestrator && isScheduleStart(it)) || briefOf(s, it) != null);
  // Every read of the record's end asked for, counted, and the count's latest to land: the reply
  // stays as its turn ends until a read asked since has landed.
  const readsAsked = useRef(0);
  const [readLanded, setReadLanded] = useState(0);
  // The reads of what's new since this read's first page (`askNewer`): none until it lands.
  const newer = useRef<NewerReads>(newerReads(s.key));
  useEffect(() => {
    const read = ++reading.current;
    const at = Date.now();
    const asking = ++readsAsked.current;
    const reads = newerReads(s.key);
    newer.current = reads;
    setAsked(read);
    jumped.current = null;
    seeking.current = null;
    readAhead.current = new Map();
    if (!shown.current) setLoaded(false);
    loading.current = true;
    const notice = `conversation:${s.key}`;
    sessionPage(s.key, null)
      .then((p) => {
        if (read !== reading.current) return;
        // Cleared before setItems so useLayoutEffect(place) can immediately load an earlier page
        // when the first page folds shorter than the viewport, instead of waiting on .finally().
        loading.current = false;
        failed.current = null;
        clearNotice(notice);
        const now = onto(read === 1 ? kept : NOTHING_KEPT, p);
        anchor.current = read > 1 || follows() ? { kind: 'end' } : scrolledIn(kept.items, now.items, scroller.current);
        setError(null);
        setEarlier(null);
        setItems(now.items);
        placeBefore(now.before);
        after.current = p.after;
        reads.ready = true;
        setReadLanded(asking);
        setLanded(read);
        setLoaded(true);
        if (now.before != null && now.items[0]?.kind !== 'you') void lookBack(read, now.before);
      })
      .catch((e: unknown) => {
        if (read !== reading.current) return;
        loading.current = false;
        failed.current = { at, away: false, tried: failed.current?.tried ?? false };
        setFailures((n) => n + 1);
        setError({ why: errorText(e), away: awayNow.current });
        setLoaded(true);
        // Away, the line at the end says why, and nothing's wrong with the conversation.
        if (shown.current && !awayNow.current) reportNotice(failedNotice(notice, 'A conversation isn’t updating', `Couldn’t read “${title.current}” again; what was read before stays`, e));
      });
    // The prompt before the first page, read back a page at a time.
    const lookBack = async (read: number, at: number | null) => {
      for (let i = 0; i < LOOK_BACK && at != null; i++) {
        // Only a heading for the prompt before the first page; without it there's none.
        const p = await pageAt(s.key, at).catch(() => null);
        if (!p || read !== reading.current) return;
        // Skip an orchestrator's opening schedule prompt: Codealong sent it and foldQuietRuns
        // folds it away when its run found nothing, so pinning it from an earlier page would leave
        // a banner over a folded thread that clicking cannot reach. A brief isn't yours either.
        const you = [...p.items].reverse().find((it, rev) => it.kind === 'you' && !(p.before == null && rev === p.items.length - 1 && openedFor.current(it)));
        if (you) return setEarlier(you);
        at = p.before;
      }
    };
  }, [s.key, s.continues, again, pageAt, placeBefore, shown, title, openedFor, awayNow, kept, follows]);
  useKeepThread(record, current, recordItems, before);

  const loadOlder = useCallback(() => {
    if (loading.current || more == null || !current) return;
    loading.current = true;
    const read = reading.current;
    const el = scroller.current;
    const at = more;
    pageAt(s.key, at)
      .then((p) => {
        if (read !== reading.current) return;
        loading.current = false;
        readAhead.current.delete(at);
        anchor.current = keptAt(el);
        setItems((old) => [...p.items, ...old]);
        placeBefore(p.before);
      })
      .catch(() => {
        if (read === reading.current) loading.current = false;
        seeking.current = null;
      });
  }, [s.key, more, current, pageAt, placeBefore]);

  /** Lays out pages read back from where the ones shown begin, nearest first, in one go: the way
   *  back to what ⌘F found. Not while a page is on its way in, which would come in twice. */
  const show = useCallback(
    (pages: { at: number; page: TranscriptPage }[]) => {
      if (loading.current || pages.length === 0 || pages[0].at !== shownBefore.current) return false;
      const el = scroller.current;
      for (const { at } of pages) readAhead.current.delete(at);
      anchor.current = keptAt(el);
      setItems((old) => [...[...pages].reverse().flatMap((p) => p.page.items), ...old]);
      placeBefore(pages[pages.length - 1].page.before);
      return true;
    },
    [placeBefore],
  );

  // As the session goes on: what's new since the last read, and once a read lands, what came while
  // it was on its way. OpenCode rereads a message still streaming, so an item already here is
  // replaced by its place.
  // Each read that lands is taken in, though another was asked for since: dropping it left the
  // thread behind for as long as its session changed faster than it was read. Not one that lands
  // after a read asked later, which has all it has, and taken in after it would put what came
  // before after what's new. One read on its way doesn't hold up the next, which may come back
  // first from a machine away for a moment.
  const askNewer = useCallback((): Promise<void> => {
    const reads = newer.current;
    // Before its first page lands, that read has the end.
    if (!reads.ready) return Promise.resolve();
    const asking = ++readsAsked.current;
    reads.asked = asking;
    // Only this read's: another session's, a read from the start or a panel gone takes it over.
    const ours = () => newer.current === reads;
    // Only the latest asked says whether the conversation is updating: one a reload or the
    // session's going on asked again after it says nothing, however it ends.
    const notice = `conversation:${reads.key}`;
    const says = () => ours() && reads.asked === asking;
    return sessionNewer(reads.key, after.current)
      .then((p) => {
        if (!ours() || asking < reads.landed) return;
        reads.landed = asking;
        if (says()) clearNotice(notice);
        // After the record's read, which may have the message now. A question that waits
        // changes the status without a line written.
        askStream(reads.key, () => ours() && reads.landed === asking);
        setReadLanded(asking);
        if (p.items.length === 0) return;
        noteRead(p.items);
        after.current = p.after;
        if (follows()) anchor.current = { kind: 'end', slides: true };
        const fresh = new Set(p.items.map((it) => it.cursor));
        setItems((old) => [...old.filter((it) => !fresh.has(it.cursor)), ...p.items]);
      })
      .catch((e: unknown) => void (says() && !awayNow.current && reportNotice(failedNotice(notice, 'A conversation isn’t updating', `Couldn’t read what’s new in “${title.current}”; it’s asked again as the session goes on`, e))));
  }, [askStream, follows, title, awayNow]);
  // As its record grows, and as a board says it did something, for one whose record says nothing.
  useRecordGrew(s.key, askNewer);
  // And once its machine is back, whatever its feed says changed: what was kept here can be from
  // long before it went.
  useEffect(() => {
    if (loaded && !error && current && !isAway) void askNewer();
  }, [s.lastActivity, s.status, loaded, error, current, isAway, askNewer, reloads]);
  // A panel gone asks nothing more.
  useEffect(() => () => void (newer.current = newerReads('')), []);

  /** Lands the view as `anchor` says, once what was read or written in has laid out: after the
   *  items here, and after the reply streaming in (`Writing`). */
  const place = useCallback(() => {
    const el = scroller.current;
    const a = anchor.current;
    if (!el || !a) return;
    anchor.current = null;
    if (a.kind === 'keep') el.scrollTop = el.scrollHeight - a.fromEnd;
    else toEnd(el, a.slides);
    // A first page too short to scroll can't be scrolled up to load more: load it now.
    if (el.scrollHeight <= el.clientHeight + NEAR_TOP) loadOlder();
  }, [loadOlder, toEnd]);
  useLayoutEffect(place, [items, place]);
  // Its machine back, the pages before come in above, where you were at the top of what was kept.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (cut && !isAway && el && el.scrollTop < NEAR_TOP) loadOlder();
  }, [cut, isAway, loadOlder]);

  // A read that failed takes the conversation's place only when there's nothing of it to keep.
  const failedView = error !== null && items.length === 0;
  // With its machine away, or just back and not read yet, that's its last words, which the board
  // has, and no failure.
  const lastWords = failedView && (isAway || error.away);

  // An image in a prompt takes its room when it loads, after the view was placed, as the pictures
  // and films a call sent you do. One that loads while you're at the end keeps you there, and one
  // above what's in view leaves that where it was. WebKit holds no place by itself as content above grows, and the thread asks Chrome not to
  // (overflow-anchor), so the two go the same way.
  const grew = useCallback(
    (what: Element, by: number) => {
      const el = scroller.current;
      if (!el) return;
      if (follows()) toEnd(el);
      else if (what.getBoundingClientRect().top < el.getBoundingClientRect().top) el.scrollTop += by;
    },
    [follows, toEnd],
  );
  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const onImage = (e: Event) => {
      const img = e.target;
      // The files a call sent you and the pictures a reply draws say what they grew by themselves
      // (SentFiles.tsx `useGrowsThread`).
      if (!(img instanceof HTMLImageElement) || img.closest(GROWS_ITSELF)) return;
      grew(img, img.offsetHeight);
    };
    // A load doesn't bubble; it's heard on its way down.
    el.addEventListener('load', onImage, true);
    return () => el.removeEventListener('load', onImage, true);
    // The view is another element once an error has shown in its place.
  }, [failedView, grew]);

  // The view's own height changes with what's under it (the box as you write, a listening's strip
  // coming or going): one at the end stays there, rather than its last lines going under the edge
  // until something new comes in.
  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    let view = el.clientHeight;
    const watch = new ResizeObserver(() => {
      if (el.clientHeight === view) return;
      view = el.clientHeight;
      if (follows()) toEnd(el);
    });
    watch.observe(el);
    return () => watch.disconnect();
  }, [failedView, toEnd, follows]);

  const loadedNow = useRef(onLoaded);
  loadedNow.current = onLoaded;
  useLayoutEffect(() => {
    if (loaded) loadedNow.current?.();
  }, [loaded, s.key]);

  const onScroll = () => {
    const el = scroller.current;
    if (!el) return;
    endAt.current = stillAt(el, endAt.current);
    // Near the end is at it, but not on the way up: a reply streaming in makes room below faster
    // than a slow scroll up leaves the 40 px behind, and pulled the view back down as you went.
    atEnd.current = !scrolledUp(el, heard.current) && (endAt.current != null || el.scrollHeight - el.scrollTop - el.clientHeight < 40);
    heard.current = heardOf(el);
    if (el.scrollTop < NEAR_TOP) loadOlder();
    pin();
  };

  /** Your prompts in the view, where each starts and ends from the top of what's scrolled, in the
   *  view's own pixels as its scrollTop is: a card drawn at a zoom has rects on the screen's scale
   *  (zoom.ts `scaleOf`). */
  const promptsIn = (el: HTMLElement) => {
    const box = el.getBoundingClientRect().top;
    const scale = scaleOf(el);
    return [...el.querySelectorAll<HTMLElement>('[data-prompt]')].map((p) => {
      const r = p.getBoundingClientRect();
      return { el: p, key: p.dataset.prompt ?? '', at: (r.top - box) / scale + el.scrollTop, end: (r.bottom - box) / scale + el.scrollTop };
    });
  };
  const padOf = (el: HTMLElement) => parseFloat(getComputedStyle(el).paddingTop) || 0;

  /** Pins the prompt behind what's in view once the whole of it is above the top: one read, or
   *  the one before the pages read. Scrolling up reads that one's page in, and it's in view or
   *  below then, never behind: no prompt read is behind what's in view, and nothing's pinned. */
  const pin = () => {
    const el = scroller.current;
    if (!el) return;
    const prompts = promptsIn(el);
    const behind = prompts.filter((p) => p.at < el.scrollTop + padOf(el) + 2).pop();
    const back = before != null && earlier ? keyOf(earlier) : null;
    const off = behind ? (behind.end < el.scrollTop + 8 ? behind.key : null) : back && !items.some((it) => keyOf(it) === back) && !prompts.some((p) => p.key === back) ? back : null;
    const text = off && promptText.get(off);
    const next = off && text != null ? { key: off, text } : null;
    setPinned((was) => (was?.key === next?.key && was?.text === next?.text ? was : next));
  };

  pinNow.current = pin;

  /** Brings one of your prompts to the top of the view, and marks it for a moment. */
  const bringUp = (el: HTMLElement, to: { el: HTMLElement; key: string; at: number }) => {
    el.scrollTop = to.at - padOf(el);
    jumped.current = { key: to.key, offset: to.at - el.scrollTop };
    // Marked, since one near the end can't come all the way up.
    flash(to.el, 'is-landed');
  };

  /** Brings one of your prompts to the top, reading back to it when it's before the pages read. */
  const goTo = (key: string) => {
    const el = scroller.current;
    if (!el) return;
    const to = promptsIn(el).find((p) => p.key === key);
    if (to) return bringUp(el, to);
    if (more == null) return;
    seeking.current = { key };
    loadOlder();
  };

  /** Brings your previous (-1) or next (1) prompt to the top of the view. */
  const jump = (dir: -1 | 1) => {
    const el = scroller.current;
    if (!el) return;
    const pad = padOf(el);
    const prompts = promptsIn(el);
    const last = jumped.current;
    const was = last && prompts.find((p) => p.key === last.key && Math.abs(p.at - el.scrollTop - last.offset) < 2);
    // From the prompt it brought up last; from the end, where the latest prompt is the one before
    // even while it's in view; else from the top of the view.
    const from = was ? was.at : dir < 0 && atEnd.current ? Infinity : el.scrollTop + pad;
    const to = dir < 0 ? prompts.filter((p) => p.at < from - 2).pop() : prompts.find((p) => p.at > from + 2);
    if (!to) {
      if (dir < 0 && more != null) {
        seeking.current = { key: null };
        loadOlder();
        return;
      }
      jumped.current = null;
      if (dir < 0) el.scrollTop = 0;
      else toEnd(el);
      return;
    }
    bringUp(el, to);
  };
  const jumpNow = useRef(jump);
  jumpNow.current = jump;
  const goToNow = useRef(goTo);
  goToNow.current = goTo;

  // Each page read while looking further up: searched once it's laid out and the view is back
  // where it was.
  useLayoutEffect(() => {
    const want = seeking.current;
    if (!want) return;
    seeking.current = null;
    if (want.key == null) jumpNow.current(-1);
    else goToNow.current(want.key);
  }, [items]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.key !== 'ArrowUp' && e.key !== 'ArrowDown') || !(held(e, 'Cmd') || held(e, 'Shift', 'Cmd')) || e.isComposing || e.defaultPrevented) return;
      const el = scroller.current;
      if (!el || el.getClientRects().length === 0) return;
      // Settings and the rename sheet keep the keys while they're open.
      const modal = document.querySelector('[aria-modal="true"]');
      if (modal && !modal.contains(el)) return;
      // In a text box they move its cursor, all but ⌘⇧ in this panel's own box, where selecting
      // to the start of a reply is seldom what's meant.
      const at = document.activeElement as HTMLElement | null;
      const field = at instanceof HTMLInputElement || at instanceof HTMLTextAreaElement || at instanceof HTMLSelectElement || !!at?.isContentEditable;
      if (field && !(e.shiftKey && at.closest('.ca-composer') && el.parentElement?.contains(at))) return;
      // Ahead of the window's own keys, where ⌘↑ would move along the list.
      e.preventDefault();
      e.stopPropagation();
      jumpNow.current(e.key === 'ArrowUp' ? -1 : 1);
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, []);


  // An orchestrator's runs that found nothing fold into a line each (orchestrators.ts), which
  // starts afresh as any note does.
  const toolDisplay = useToolDisplay();
  const compactTools = toolDisplay !== 'detailed';
  const orchestrating = !!s.orchestrator;
  const fromStart = before == null;
  const folded = useMemo(() => (orchestrating ? foldQuietRuns(items, fromStart) : items), [items, orchestrating, fromStart]);
  // A session that listens (listen.rs): what Codealong told it is drawn as what it is (the
  // meeting's lines, that it began, that it ended), and an answer that says there's nothing to
  // say, a dash, as it's asked to give most of the time, isn't drawn at all.
  const told = useMemo(() => new Map(items.filter((it) => it.kind === 'codealong').flatMap((it) => [toldIn(it.text)].flatMap((t) => (t ? [[it, t] as const] : [])))), [items]);
  const undrawn = useCallback((it: TranscriptItem) => told.size > 0 && it.kind === 'agent' && saysNothing(it.text), [told]);
  const rawRows = useMemo(() => rowsOf(folded, toolDisplay), [folded, toolDisplay]);
  // Your messages to it still on their way, less the ones its record has now, and what its
  // harness or Codealong holds until the turn ends (QueuedMessages.tsx).
  const queue = useQueuedMessages(s);
  const { queued, visibleSends } = queue;
  const { showing: sent, found } = useMemo(() => inRecord(queue.sends, items, claimedIn(s.key)), [queue.sends, items, s.key]);
  const showing = useMemo(() => visibleSends(sent), [visibleSends, sent]);
  const saidKey = useSaidKey(s.key, found);
  // A live reply goes on showing after the record has it, until the stream lets it go: an ACP
  // stream at the next call or the turn's end, a Claude Code session's as the next message begins
  // or a read asks (claude/live.rs). What the record says (`recordedOf`), wherever a call or a
  // prompt came after it, doesn't show again. While a message of yours is on its way, the reply to
  // it could say the same as the last.
  const recorded = useMemo(() => (showing.some((a) => a.change.kind === 'send' && !a.change.working) ? NOTHING_RECORDED : recordedOf(items)), [items, showing]);
  const recordedNow = useLatest(recorded);
  const turnKey = useMemo(() => turnOf(items), [items]);
  const turnNow = useLatest(turnKey);
  // The board that says the turn ended comes ahead of the read of the record it sets off, so the
  // reply stays until a read asked since has landed, with the record's copy.
  // `asked`: the reads asked for as it last started or ended.
  const [turn, setTurn] = useState({ active, asked: -1 });
  if (turn.active !== active) setTurn({ active, asked: readsAsked.current });
  const live = active || readLanded <= turn.asked;
  // A message that leaves the live reply before the record's copy is read is kept where it was
  // (liveReply.ts `Left`) while its turn goes on, and the record read for it now, not once a
  // board says it changed.
  useEffect(() => {
    reply.onLeave = (text) => {
      if (recordHas(text, recordedNow.current)) return null;
      void askNewer();
      return turnNow.current;
    };
    return () => {
      reply.onLeave = null;
    };
  }, [reply, askNewer, recordedNow, turnNow]);
  useLayoutEffect(() => reply.settle(live ? turnKey : null, recorded), [reply, live, turnKey, recorded]);
  const writes = useSyncExternalStore(reply.subscribe, () => reply.shows(live, recorded));
  // While a new prompt shows below the record, Working and any live reply belong to it.
  // Unfolding the previous turn here would lay out all its steps until the prompt is read back.
  const activeInRecord = (active || writes) && !showing.some(startsNewTurn);
  const rows = useMemo(() => foldTurns(rawRows, { mode: toolDisplay, active: activeInRecord, undrawn }), [rawRows, toolDisplay, activeInRecord, undrawn]);
  // Runs go by what's drawn: a run's time under a dash that isn't would be lost.
  const headings = useMemo(() => headingsOf(folded.filter((it) => !undrawn(it))), [folded, undrawn]);
  const first = fromStart ? items.find((it) => it.kind !== 'note') : undefined;
  const { helper, origin } = s;
  const brief = useMemo(() => briefOf({ helper, origin }, first), [helper, origin, first]);
  // A reply streaming in starts a run of its own after yours on their way or another speaker, and
  // otherwise goes on with the agent's, whose time it then says under it (`headingsOf` `open`).
  const startsRun = showing.length > 0 || heads(headings.last, 'agent', now);
  const goesOn = writes && !startsRun;
  // The reply streaming in says when under it instead of the message it goes on from.
  const feet = useMemo(() => feetOf(rows, headings.footed, goesOn ? headings.open : null), [rows, headings, goesOn]);
  // Your prompts' words by key, for the pin: those read, the one before them, and yours on the way.
  const promptText = useMemo(() => {
    const words = new Map<string, string>();
    // A prompt that was only an image has no words of its own.
    const of = (text: string) => snippet(text, 1200) || 'Image';
    if (before != null && earlier) words.set(keyOf(earlier), pinText(earlier));
    for (const it of folded) if (it.kind === 'you' && !(brief && it === first)) words.set(keyOf(it), pinText(it));
    for (const a of showing) if (a.change.kind === 'send') words.set(sentKey(a.id), of(a.change.text));
    for (const m of queued) words.set(queuedKey(m), of(m.text));
    return words;
  }, [folded, before, earlier, showing, queued, brief, first]);
  useLayoutEffect(pin, [items, loaded, promptText, earlier, before]);
  useEffect(() => {
    for (const f of found) delivered(f.id, f.as);
  }, [found]);
  // The working line, and its tip, keep you at the end as they come.
  const follow = useCallback(() => {
    const el = scroller.current;
    if (el && follows()) toEnd(el, slidesNow(anchor.current));
  }, [toEnd, follows]);
  // So does the line that says its machine is away (AwayLine.tsx), as it comes and goes.
  useLayoutEffect(follow, [isAway, follow]);
  // A message you just sent, or one queued, brings the view to the end, wherever you'd scrolled.
  const yours = showing.length + queued.length;
  const shownSends = useRef(0);
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && yours > shownSends.current) toEnd(el, true);
    shownSends.current = yours;
  }, [yours, toEnd]);
  // The latest prompt the session took back goes back in the box below, as Claude Code puts it
  // back in its own, while nothing came after it and nothing of yours is on its way.
  const lastItem = items[items.length - 1];
  useEffect(() => {
    if (answeredBelow && lastItem?.kind === 'you' && lastItem.withdrawn && yours === 0) putBack(s.key, keyOf(lastItem), lastItem.text);
  }, [answeredBelow, lastItem, yours, s.key]);
  // The last call with no answer yet is what's running, or what the session waits on you for.
  const pending = useMemo(() => {
    const answered = new Set(items.filter((it) => it.kind === 'result' && it.id).map((it) => it.id));
    const last = [...items].reverse().find((it) => it.kind !== 'result');
    if (!last || last.kind !== 'tool' || last.output != null || (last.id && answered.has(last.id))) return null;
    return keyOf(last);
  }, [items]);
  const askHere = answeredBelow ? undefined : onOpen;
  // Kept while their answers are, which the rows that call them render by (`memoRow`'s reads).
  const { status, need, stalledSince, asks } = s;
  const stateOf = useCallback((it: TranscriptItem) => callState(it, pending, { status, need, stalledSince, asks }), [pending, status, need, stalledSince, asks]);
  // The call the box below shows, questions to answer or a call to allow, has no line here: the box
  // stands in its place at the conversation's end (questionsBox.ts).
  const shownBelow = useShownCall(s.key);
  const inBox = useCallback((it: TranscriptItem) => stateOf(it) === 'asks' && showsCall(shownBelow, it), [stateOf, shownBelow]);

  // A follow-up Codex offers (Markdown.tsx FollowUp) goes in the box below, where there is one, as
  // a prompt taken back does.
  const followUp = useCallback((prompt: string) => void putBack(s.key, `followup:${prompt}`, prompt, true), [s.key]);

  const toolOutputLoader = useToolOutputLoader(s.key);

  // ⌘F finds in it as in the rest of the window, and in its pages further back (ThreadFind.tsx).
  useThreadFind({ key: s.key, scroller, roots: FIND_IN, ready: loaded && current, read: reading.current, before: more, pageAt, show }, find);

  const renderRow = (r: ThreadRow): ReactNode => {
    if (r.kind === 'turn') return <TurnFoldView key={r.id} row={r} renderRow={renderRow} />;
    const calls = (row: ReactNode) => (
      <WithWhen key={rowKey(r)} at={feet.get(rowKey(r))} now={now}>
        {row}
      </WithWhen>
    );
    if (r.kind === 'tools') return calls(<ToolRun calls={r.calls} stateOf={stateOf} inBox={inBox} compact={compactTools} onOpen={askHere} />);
    if (r.kind === 'answers') {
      const rewind = onRewind && r.questions.length > 0 && !r.result.earlier ? { label: `${rewindTitle(r.questions.length > 1)}…`, run: () => onRewind(r.result, r.questions) } : undefined;
      const head = headings.headed.get(keyOf(r.result));
      const foot = feet.get(rowKey(r));
      return <Said key={saidKey(r.result)} item={r.result} asked={r.questions} now={foot === undefined ? 0 : now} who="You" head={head} foot={foot} onMenu={onMenu} action={rewind} />;
    }
    const it = r.item;
    if (it.kind === 'tool') return calls(inBox(it) ? null : <ToolLine item={it} result={r.result} state={stateOf(it)} compact={compactTools} onOpen={askHere} />);
    if (it.kind === 'note' && it.blocked) return <BlockedNote key={keyOf(it)} items={items} item={it} times={r.times} working={s.status === 'working'} />;
    if (it.kind === 'note') {
      // Where the turn was stopped stands out: otherwise only the call it cut short,
      // marked failed, said so.
      return (
        <div key={keyOf(it)} className={cx('ca-thread-note', it.stop && 'is-stop')}>
          {it.stop && <Icon name="player-stop" size={11} stroke={2} />}
          {it.text}
        </div>
      );
    }
    const heard = told.get(it);
    if (heard) return <Told key={keyOf(it)} told={heard} />;
    if (undrawn(it)) return null;
    const shown = told.size > 0 && it.kind === 'agent' ? { ...it, text: asCue(it.text) } : it;
    const again = it.withdrawn && answeredBelow && !s.hostApp && !it.earlier ? () => putBack(s.key, keyOf(it), it.text, true) : undefined;
    // What Codealong or another session sent says who sent it. Yours and the agent's
    // say nothing: your bubble says it's yours, and the header names its account.
    const label = sentBy(it);
    const head = headings.headed.get(keyOf(it));
    // What's neither yours nor the agent's is a card (MessageCard.tsx): Codealong's own
    // message a line saying what it comes to, which opens to the whole, and another
    // session's who it's from and its first lines; when, as its heading would say it (a
    // record without a time goes by the one before). One its session took back shows
    // whole, saying so, with a way to put it back.
    const at = head || it.at;
    const started = brief && it === first ? brief : undefined;
    if (started || isCarded(it))
      return <SentCard key={keyOf(it)} item={it} brief={started} at={at} now={now} sessionKey={s.key} onMenu={onMenu} action={started && messageFork(it, true, s, onFork)} />;
    // The clock only for one that ends a run, which says how long ago under it: the others
    // needn't render as it moves. A reply streaming in after it that goes on with its run
    // says when under it instead.
    const foot = feet.get(keyOf(it));
    return <Said key={saidKey(it)} item={shown} result={r.result} now={foot === undefined ? 0 : now} label={label} who={it.kind === 'you' ? you : (label ?? s.account)} head={head} foot={foot} toYou={saidToYou(toYou, it)} onPutBack={again} onMenu={onMenu} action={messageFork(it, it === first, s, onFork)} />;
  };

  if (lastWords)
    return (
      <LastWords session={s} away={away} reading={!loaded} now={now}>
        {notes.map((n) => n.node)}
      </LastWords>
    );
  if (failedView) {
    return (
      <div className="ca-thread is-fallback">
        <p className="ca-empty">{error.why}</p>
        {fallback}
        {/* What the team said about it, which needs none of its record. */}
        {notes.map((n) => n.node)}
      </div>
    );
  }
  return (
    <RunContext.Provider value={run ?? null}>
      <FollowUpContext.Provider value={answeredBelow ? followUp : null}>
        <PicturesOf session={s.key}>
          <ThreadToolOutput.Provider value={toolOutputLoader}>
            <ThreadGrows.Provider value={grew}>
            <div className={cx('ca-thread', cut && 'is-away')} ref={scroller} onScroll={onScroll}>
              {/* Takes no room: it floats over the top of the view while it has a prompt to show. */}
              <div className="ca-thread-pin">
                {pinned && (
                  <button
                    type="button"
                    className="ca-thread-pinned"
                    title={keysIn('Go to this prompt (⌘⇧↑)')}
                    // The cursor stays in the box below.
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => goTo(pinned.key)}
                  >
                    <span className="ca-thread-pintext">{pinned.text}</span>
                    <Icon name="arrow-up" size={12} />
                  </button>
                )}
              </div>
              {!loaded && <Reading what="Reading the conversation…" place="session" late />}
              {/* The start of the session says itself: the first prompt is at the top. */}
              {loaded && before != null && <div className="ca-thread-start">{earlierWords(away)}</div>}
              {/* Yours on their way come after the record's. Opening a session Codealong runs itself
                  shows this conversation again: there's nowhere else to look for one. */}
              <RowsAndNotes rows={rows} notes={notes} fromStart={fromStart} loaded={loaded} render={renderRow} sent={showing.map((a) => sentRow(a, { now, sessionKey: s.key, onOpen: s.hosted ? undefined : onOpen, who: you }))} />
              <Writing
                reply={reply}
                active={live}
                recorded={recorded}
                now={now}
                label={s.status === 'working' && !away ? 'Writing' : undefined}
                who={s.account}
                // Yours on their way are above it.
                head={startsRun ? now : undefined}
                onMenu={onMenu}
                onShown={place}
              />
              {loaded && items.length === 0 && yours === 0 && !writes && <p className="ca-empty">Nothing said yet.</p>}
              {/* Not for one gone silent, which its header speaks for. One that waits on a command
                  you allowed in your terminal, or whose turn is over and waits on a command it left
                  running in the background, says what it waits on. */}
              {loaded && !away && <SessionActivity session={s} tips={tips} reply={reply} pending={pending != null} onGrow={follow} />}
              {/* Not for a reply that asks you something: its excerpt is the reply's own question
                  (board.rs `needs_your_answer`), which ends the conversation just above. Nor while
                  the box below shows a call, which says what this would: a harness can hold back
                  the call until it's answered (Claude Code writes a question to its record only
                  then), so the conversation has no line for the box to stand in for. */}
              {s.status === 'needs' && !pending && s.excerpt && (!s.asks || away) && !shownBelow && (
                <div className="ca-thread-tool is-asks">
                  <div className="ca-thread-askrow">
                    <span>
                      <Rich text={s.excerpt} now={now} />
                    </span>
                    {/* A question in its reply is answered in the box below; a helper that waits before
                        it starts, on its line under the title, not where this session runs;
                        anything else where it runs. */}
                    {!s.asks && !answeredBelow && needOf(s) !== 'start' && (
                      <Button size="sm" icon="arrow-up-right" onClick={onOpen}>
                        Open to answer
                      </Button>
                    )}
                  </div>
                </div>
              )}
              {loaded && <AwayLine away={away} shown="page" working={s.status === 'working'} now={now} />}
              {/* After the turn that's running, which they wait on. */}
              <QueuedMessagesList session={s} queue={queue} now={now} answeredBelow={answeredBelow} away={away} onMenu={onMenu} />
            </div>
          </ThreadGrows.Provider>
          </ThreadToolOutput.Provider>
        </PicturesOf>
      </FollowUpContext.Provider>
    </RunContext.Provider>
  );
}
