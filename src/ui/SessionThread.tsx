// A session's conversation in its panel: your prompts, the agent's replies, and the tools it ran
// with what they gave back, read from the session's own record a page at a time (transcript.rs).
// It opens at the newest and loads older pages as you scroll up, holding your place; new steps
// come in at the bottom as the session goes on, and the view follows them while you're at the end,
// stopping as soon as you scroll up, however little.
// When a message was said shows under the last of a run of them, not each one, at its right,
// with what's said of it (Writing, Taken back): your prompt, then the agent's reply, whose earlier
// messages (between its tool calls) go without. A run ends where the speaker changes, at a note,
// or at a pause (`headingsOf`); the one going on says when under its latest message. Who said it
// is said ahead of a run's first message, for a screen reader. A message
// neither yours nor the agent's is a card (MessageCard.tsx): Codealong's says in a line what it
// comes to, which opens to the whole; another session's says who it's from and shows its first
// lines, a long one cut until it's opened; a file or an image it was sent with shows as in a
// prompt of yours (Markdown.tsx). A right-click on
// a message copies it as it was written, markdown and all, or what you'd selected in it; in a
// card the session's own menu follows.
//
// A tool call is a line; click it for its input and output. A call that read or changed a file
// names it in its line, and a click on the name opens it as a double-click in the Finder would,
// a right-click on the line offering your editor, the Finder and its path too. A run of calls folds into one line
// that keeps its latest call in view. Questions it asks you (Claude Code's AskUserQuestion) open
// as questions with their choices rather than the call's input, marked with your picks once
// they're answered, and stay out of a fold: what you answer steers the work as a prompt does, so
// your answers show where you gave them as a message of yours, each by its question's header,
// heading the agent's reply again after them. A call that made a page on the web (an artifact
// Claude Code published) says so under its line, as a link to it, and stays out of a fold; web links in a tool's output open
// too. A call that sent you files (Claude Code's SendUserFile) shows them under its line with what
// it said of them, pictures, films and recordings in place (SentFiles.tsx), and stays out of a fold too.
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
// ⌘F finds words in it as in the rest of the window (WindowFind.tsx, ThreadFind.tsx): what
// `FIND_IN` names is what's searched, the whole conversation's pages read for it, and a run of
// calls opens to show the ones it finds.

import { useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from 'react';
import { delivered, dismiss, heldWords, inRecord, steerAhead, unqueueAhead, useAhead, type Ahead } from '../ahead';
import { onHostedStream, sessionNewer, sessionPage, sessionStream } from '../api';
import { shortOf } from '../devices';
import { addToDraft, putBack } from '../drafts';
import { snippet } from '../todos';
import { absolute, agoPhrase } from '../format';
import { editsHeld, harnessOfKey, heldUntil, removesHeld, sendsHeldNow } from '../harness';
import type { DeviceTag, Harness, Question, QueuedMessage, Session, TranscriptItem, TranscriptPage } from '../types';
import { selectedForMenu, type MenuSpec } from '../contextMenu';
import { CodeBlock } from './CopyButton';
import { DescriptionView, ImagesFrom } from './DescriptionEditor';
import { FileWhy, FollowUpContext, Link, linked, Markdown, useFileActions } from './Markdown';
import { fileInLine } from '../filePaths';
import { SentFiles, ThreadGrows } from './SentFiles';
import { Button, Chip, cx, Icon, Rich, StatusGlyph } from './primitives';
import { useAside } from '../side';
import { needOf, waitsInBackground } from '../lanes';
import { answeredOf, QuestionList } from './QuestionList';
import { rewindTitle } from './EditFrom';
import { showsCall, useShownCall } from '../questionsBox';
import { RunContext, type RunPlace } from './RunButton';
import { useReloads } from '../reload';
import { errorText } from '../report';
import { clearNotice, failedNotice, reportNotice } from '../notices';
import { useLatest } from '../latest';
import { LiveReply } from '../liveReply';
import { memoRow } from './memoRow';
import { shownText } from '../threadFind';
import { says } from '../windowFind';
import { scaleOf } from '../zoom';
import { useThreadFind, type FindAsk } from './ThreadFind';
import { FindContext } from './WindowFind';
import { Reading } from './Tip';
import { Waiting, Working } from './Working';
import { held, keysIn } from '../platform';
import { asCue, saysNothing, toldIn } from '../listening';
import { foldQuietRuns, isScheduleStart } from '../orchestrators';
import { Told } from './Listening';
import { CodealongCard, PeerCard, peerLabel } from './MessageCard';
import { useToolDisplay } from '../toolDisplay';
import { foldTurns, hasAnswers, itemKey as keyOf, rowsOf, summarizeTools, summaryIcon, turnFoldLabel, turnMatchesFind, type ThreadRow, type ToolCall } from '../turnFolds';

export { rowsOf };

/** Loads the page before once you're this close to the top. */
const NEAR_TOP = 240;
/** Pages read back past the first, looking for the prompt behind it, before giving up. */
const LOOK_BACK = 16;
/** A message this long after the step before it heads itself again, though the same speaker said
 *  the one before: the agent woken by a background job's report long after it went quiet. */
const PAUSE = 10 * 60_000;
/** What ⌘F searches: your prompts, the replies (another session's message among them, which
 *  reads as one), what Codealong sent by itself (its card opens while the find is in it), notes, the calls' lines, a call's input and output once it's open, the commands
 *  you ran with what they printed, the page a call made, and the files a call sent you, by what
 *  it said of them and their names. Of your answers to questions, what you answered: a question's
 *  header beside it would run into it. */
const FIND_IN = '.ca-thread-you:not(.ca-thread-answers), .ca-thread-answer, .ca-thread-agent, .ca-thread-codealong, .ca-thread-note, .ca-thread-toollabel, .ca-thread-tooldetail, .ca-thread-ran, .ca-thread-madetitle, .ca-thread-sentcaption, .ca-thread-sent .ca-md-file-name';

/** Who spoke last, and when the last step was (0 when its record didn't say). */
export interface Speaker {
  kind: 'you' | 'agent' | 'codealong' | 'peer' | null;
  at: number;
}

/** Whether a message heads itself, after `last`: where the speaker changes, or after a pause. */
export function heads(last: Speaker, kind: 'you' | 'agent' | 'codealong' | 'peer', at: number): boolean {
  return kind !== last.kind || (at > 0 && last.at > 0 && at - last.at >= PAUSE);
}

/** Your prompts Edit from here can go back to (`SessionThreadProps.onEdit`), by key: ones you
 *  wrote, not commands you ran nor prompts the session took back, with something of the agent's
 *  before them, which there may be above a page that doesn't begin at the session's start. */
export function editablePrompts(items: TranscriptItem[], fromStart: boolean): Set<string> {
  const out = new Set<string>();
  let answered = !fromStart;
  for (const it of items) {
    if (it.kind === 'agent' || it.kind === 'tool') answered = true;
    else if (it.kind === 'you' && answered && !it.withdrawn && it.input == null && it.text.trim()) out.add(keyOf(it));
  }
  return out;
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

/** Marks an element for a moment with a class whose animation shows it, again if it's marked. */
function flash(el: HTMLElement, mark: string) {
  el.classList.remove(mark);
  void el.offsetWidth;
  el.classList.add(mark);
}

/** The icon for a tool, by the start of its label. */
function toolIcon(label: string): string {
  const name = label.split(' · ')[0].toLowerCase();
  if (/bash|shell|exec|command/.test(name)) return 'terminal';
  if (/edit|write|patch|notebook/.test(name)) return 'code';
  if (/read|view/.test(name)) return 'file';
  if (/grep|glob|search|find/.test(name)) return 'search';
  if (/agent|task/.test(name)) return 'sparkles';
  if (/artifact/.test(name)) return 'world';
  return 'bolt';
}

type Scrolls = { scrollTop: number; scrollHeight: number; clientHeight: number };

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

/** A question call's line: what it asks about, by the questions' headers when they all have one. */
export function questionsLine(questions: Question[]): string {
  const headers = questions.map((q) => q.header).filter(Boolean);
  const about = headers.length === questions.length ? headers.join(', ') : questions[0].question;
  return `Asks you · ${about}`;
}

/** A page on the web a call made, or a prompt of yours was about: its title as a link to it, then
 *  what was done with it or where in it you were. */
function MadeLine({ link }: { link: NonNullable<TranscriptItem['link']> }) {
  return (
    <div className="ca-thread-made">
      <Link url={link.url} plain>
        <span className="ca-thread-madetitle">{link.title}</span>
        <Icon name="arrow-up-right" size={12} />
      </Link>
      {link.note && <span className="ca-meta">{link.note}</span>}
    </div>
  );
}

function ToolLineView({ item, result, state, compact = false, onOpen }: { item: TranscriptItem; result?: TranscriptItem; state: 'done' | 'running' | 'asks' | 'open'; compact?: boolean; onOpen?: () => void }) {
  const questions = item.questions?.length ? item.questions : null;
  // Questions it waits on you for show without a click, unless the reply area below shows them.
  const [open, setOpen] = useState(!!questions && state === 'asks' && !!onOpen);
  const output = item.output ?? result?.output;
  const failed = item.failed || !!result?.failed;
  const detail = questions || item.input || output;
  const link = item.link ?? result?.link;
  // The file it read or changed, by its name in the line, which opens it on a click and offers
  // its menu on a right-click (Markdown.tsx `useFileActions`). A session on another device has
  // its files there, so there it's only named.
  const away = useContext(ImagesFrom);
  const file = away ? undefined : item.file;
  const files = useFileActions({ path: file ?? '', line: null }, 'file');
  const named = item.file && !questions ? fileInLine(item.text, item.file) : null;
  const glyph = <Icon name={questions ? 'help' : item.sent ? 'paperclip' : toolIcon(item.text)} size={13} />;
  const status =
    state === 'running' ? (
      <StatusGlyph status="working" size={11} />
    ) : state === 'asks' ? (
      <span className="ca-thread-asks">Waiting for you</span>
    ) : failed ? (
      <Icon name="x" size={12} stroke={2.25} title="Failed" />
    ) : !compact && (result || item.output != null) ? (
      <Icon name="check" size={12} stroke={2.25} title="Done" />
    ) : null;
  const chevron = detail && <Icon name={open ? 'chevron-down' : 'chevron-right'} size={12} />;
  // The file's name as it's called, between the words around it in the line.
  const parts = (name: ReactNode) =>
    named && (
      <>
        <span className="ca-thread-toolpart">
          <Rich text={named.before} now={0} />
        </span>
        {name}
        <span className="ca-thread-toolpart">
          <Rich text={named.after} now={0} />
        </span>
      </>
    );
  return (
    <div className={cx('ca-thread-tool', compact && 'is-compact', failed && 'is-failed', state === 'asks' && 'is-asks')}>
      {named && file ? (
        // Two things to do, each a control of its own: the name opens the file, the chevron the
        // call's input and output, as a click anywhere else on the line does too (on one with
        // nothing more to show, it opens the file).
        <div className="ca-thread-toolhead" onClick={detail ? () => setOpen(!open) : files.open} onContextMenu={files.menu}>
          {glyph}
          <span className="ca-thread-toollabel is-file">
            {parts(
              <button
                type="button"
                className="ca-thread-toolfile"
                title={`Open ${file}`}
                onClick={(e) => {
                  e.stopPropagation();
                  files.open();
                }}
              >
                <code className="ca-ic ca-ic-path">{named.name}</code>
              </button>,
            )}
          </span>
          {status}
          {/* Its click goes on to the line's. */}
          {detail && (
            <button type="button" className="ca-thread-tooltoggle" aria-expanded={open} aria-label={open ? 'Hide input and output' : 'Show input and output'}>
              {chevron}
            </button>
          )}
        </div>
      ) : (
        <button type="button" className="ca-thread-toolhead" aria-expanded={open} disabled={!detail} onClick={() => setOpen(!open)}>
          {glyph}
          <span className="ca-thread-toollabel">{named ? parts(<code className="ca-ic">{named.name}</code>) : <Rich text={questions ? questionsLine(questions) : item.text} now={0} />}</span>
          {status}
          {chevron}
        </button>
      )}
      <FileWhy why={files.why} />
      {link && <MadeLine link={link} />}
      {item.sent && <SentFiles sent={item.sent} at={item.cursor} />}
      {state === 'asks' && onOpen && (
        <div className="ca-thread-askrow">
          <span>{questions ? 'It’s asking you.' : 'It’s waiting for your approval.'}</span>
          <button type="button" className="ca-btn ca-btn--secondary ca-btn--sm" onClick={onOpen}>
            <Icon name="arrow-up-right" size={13} />
            <span>Open to answer</span>
          </button>
        </div>
      )}
      {open && questions && (
        <div className="ca-thread-tooldetail">
          <QuestionList questions={questions} answers={result?.answers} />
          {/* Declined, or refused: why, from its result. Answered, the picks above say it all. */}
          {failed && output && <CodeBlock text={output} className="ca-thread-out is-failed" />}
        </div>
      )}
      {open && !questions && (
        <div className="ca-thread-tooldetail">
          {item.input && <CodeBlock text={item.input} className="ca-thread-in" run={item.shell && state !== 'asks' ? { folder: item.cwd } : undefined} />}
          {output && (
            <CodeBlock text={output} className={cx('ca-thread-out', failed && 'is-failed')}>
              {linked(output)}
            </CodeBlock>
          )}
        </div>
      )}
    </div>
  );
}

function ToolRunView({ calls, stateOf, inBox, compact = false, onOpen }: { calls: ToolCall[]; stateOf: (it: TranscriptItem) => 'done' | 'running' | 'asks' | 'open'; inBox: (it: TranscriptItem) => boolean; compact?: boolean; onOpen?: () => void }) {
  // Folded until you open it, or while ⌘F finds one of the calls it folds away; a click says
  // which from then on.
  const [opened, setOpen] = useState<boolean | null>(null);
  const last = calls[calls.length - 1];
  const lastState = stateOf(last.item);
  // In compact / folded modes, a finished run collapses all its calls into one plain-English
  // summary line; only an actively running or waiting call stays exposed underneath it.
  const exposeLast = !compact || lastState === 'running' || lastState === 'asks';
  const folded = exposeLast ? calls.slice(0, -1) : calls;
  const finding = useContext(FindContext);
  const open = opened ?? (!!finding && folded.some((c) => says(finding, shownText(c.item))));
  const names = [...new Set(folded.map((c) => c.item.text.split(' · ')[0]))].slice(0, 4).join(', ');
  const failed = folded.filter((c) => c.item.failed || c.result?.failed).length;
  return (
    <div className={cx('ca-thread-run', compact && 'is-compact')}>
      {compact ? (
        <button type="button" className="ca-thread-runhead is-compact" aria-expanded={open} onClick={() => setOpen(!open)}>
          <Icon name={summaryIcon(folded)} size={13} />
          <span className="ca-thread-runlabel">{summarizeTools(folded)}</span>
          <Icon name={open ? 'chevron-down' : 'chevron-right'} size={12} className="ca-thread-runchev" />
        </button>
      ) : (
        <button type="button" className="ca-thread-runhead" aria-expanded={open} onClick={() => setOpen(!open)}>
          <Icon name={open ? 'chevron-down' : 'chevron-right'} size={12} />
          <span>
            {folded.length} tool calls · {names}
            {failed > 0 ? ` · ${failed} failed` : ''}
          </span>
        </button>
      )}
      {open && (
        <div className={cx(compact && 'ca-thread-runlist')}>
          {folded.map((c) => (
            <ToolLine key={keyOf(c.item)} item={c.item} result={c.result} state={stateOf(c.item)} compact={compact} onOpen={onOpen} />
          ))}
        </div>
      )}
      {/* The call it waits on, once the box below shows it, is the box's (questionsBox.ts). */}
      {/* Keyed, so a call that comes in after it starts as its own line, not as this one was left. */}
      {exposeLast && !inBox(last.item) && <ToolLine key={keyOf(last.item)} item={last.item} result={last.result} state={lastState} compact={compact} onOpen={onOpen} />}
    </div>
  );
}

/** A completed turn's intermediate work collapsed into one quiet "Worked for …" row (or hidden in
 *  zen mode until ⌘F matches something inside it). */
function TurnFoldView({ row, renderRow }: { row: Extract<ThreadRow, { kind: 'turn' }>; renderRow: (r: ThreadRow) => ReactNode }) {
  const [opened, setOpen] = useState<boolean | null>(null);
  const finding = useContext(FindContext);
  const grew = useContext(ThreadGrows);
  const matched = !!finding && turnMatchesFind(row.rows, finding);
  const open = opened ?? matched;
  const box = useRef<HTMLDivElement>(null);
  const height = useRef<number | null>(null);
  // When ⌘F auto-opens (or closes) a fold, keep what the user was reading anchored so the view
  // doesn't jump into the middle of the newly expanded turn before WindowFind picks the nearest
  // match. A fold the user clicked themselves stays where they clicked it.
  useLayoutEffect(() => {
    const el = box.current;
    const next = el ? el.offsetHeight : 0;
    const prev = height.current;
    height.current = next;
    if (prev !== null && next !== prev && opened === null && el && grew) grew(el, next - prev);
  }, [open, opened, grew]);
  if (row.hidden) {
    if (!matched) return null;
    return (
      <div ref={box} className="ca-thread-turnbody is-zen">
        {row.rows.map(renderRow)}
      </div>
    );
  }
  return (
    <div ref={box} className={cx('ca-thread-turn', open && 'is-open')}>
      <button type="button" className="ca-thread-turnhead" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span className="ca-thread-turnlabel">{turnFoldLabel(row)}</span>
        <Icon name={open ? 'chevron-down' : 'chevron-right'} size={12} />
      </button>
      {open && <div className="ca-thread-turnbody">{row.rows.map(renderRow)}</div>}
    </div>
  );
}

/** Something said: yours or the agent's, who said it ahead of it where it starts a run of them
 *  (`head`), and when under it where it ends one (`foot`, the time it was said, 0 when none was),
 *  with what's said of it (`label`: who sent it, Writing). A command you ran in the session's shell with `!` shows as the command, which can run
 *  again, and what it printed (`result`). A right-click gives `onMenu` Copy for what you'd
 *  selected and Copy message for the message as it was written, markdown and all, which marks
 *  the message for a moment once it's copied, and for a prompt of yours that can be gone back to,
 *  Edit from here… (`onEdit`). A command has its own Copy. Your answers to questions (`asked`,
 *  with `item` the call's result) are a message of yours too, whose `onEdit` is Rewind to this
 *  question…. */
function SaidView({ item, result, asked, now, label, who, head, foot, onPutBack, onMenu, onEdit }: { item: TranscriptItem; result?: TranscriptItem; asked?: Question[]; now: number; label?: string; who: string; head?: number; foot?: number; onPutBack?: () => void; onMenu?: (items: MenuSpec) => void; onEdit?: () => void }) {
  const ran = item.kind === 'you' && item.input != null;
  const answers = item.kind === 'result' ? answeredOf(asked ?? [], item.answers ?? {}) : null;
  const words = answers ? answers.map((a) => `${a.header ?? a.question}: ${a.answer}`).join('\n') : item.text;
  // Copying it went wrong: said under it for a moment, where it was asked for.
  const [unCopied, setUnCopied] = useState(false);
  useEffect(() => {
    if (!unCopied) return;
    const id = window.setTimeout(() => setUnCopied(false), 4000);
    return () => window.clearTimeout(id);
  }, [unCopied]);
  const menu = (e: React.MouseEvent<HTMLDivElement>) => {
    if (!onMenu || e.defaultPrevented) return;
    const el = e.currentTarget;
    const copy = (text: string, mark: boolean) =>
      void navigator.clipboard.writeText(text).then(
        () => mark && flash(el, 'is-copied'),
        () => setUnCopied(true),
      );
    const selected = selectedForMenu();
    const items: MenuSpec = [];
    if (selected) items.push({ label: 'Copy', accelerator: 'Cmd+C', run: () => copy(selected, false) });
    if (words.trim() && !ran) items.push({ label: 'Copy message', run: () => copy(words, true) });
    if (onEdit) items.push('separator', { label: answers ? `${rewindTitle((asked?.length ?? 0) > 1)}…` : 'Edit from here…', run: onEdit });
    if (items.length === 0) return;
    e.preventDefault();
    onMenu(items);
  };
  return (
    <div className={cx('ca-thread-said', answers ? 'is-you' : `is-${item.kind}`, item.withdrawn && 'is-withdrawn')} data-prompt={item.kind === 'you' ? keyOf(item) : undefined} onContextMenu={menu}>
      {/* Who said it, out of sight but for a screen reader, ahead of it: a label under it (who sent
          it, Writing) comes only after it's been read. */}
      {head !== undefined && <span className="ca-sr">{who}</span>}
      {ran ? (
        <div className="ca-thread-ran">
          {/* As typed in the session's box, led by its `!`. */}
          <CodeBlock text={`! ${item.input ?? ''}`} className="ca-thread-in" run={item.shell ? { folder: item.cwd, session: true } : undefined} />
          {result?.output && (
            <CodeBlock text={result.output} className="ca-thread-out">
              {linked(result.output)}
            </CodeBlock>
          )}
        </div>
      ) : answers ? (
        <YourAnswers answers={answers} />
      ) : item.kind === 'you' ? (
        <>
          <YourText text={item.text} />
          {item.link && <MadeLine link={item.link} />}
        </>
      ) : item.kind === 'codealong' ? (
        // Its files (a review handed back) open as yours do.
        <div className="ca-thread-codealong">
          <DescriptionView text={item.text} />
        </div>
      ) : item.kind === 'peer' ? (
        // Its card cuts a long one to its first lines (MessageCard.tsx).
        <div className="ca-thread-peer">
          <Markdown text={item.text} className="ca-thread-agent" />
        </div>
      ) : (
        <Markdown text={item.text} className="ca-thread-agent" />
      )}
      {/* When, under it, and what's said of it: who sent it where that's said, Writing while it's
          being written, Taken back. */}
      {(label || (foot !== undefined && (foot > 0 || item.withdrawn))) && (
        <div className="ca-thread-meta">
          {/* Said already, ahead of it, where it's who sent it. */}
          {label && (
            <span className="ca-thread-who" aria-hidden={label === who || undefined}>
              {label}
            </span>
          )}
          {foot !== undefined && (foot > 0 || item.withdrawn) && (
            <span className="ca-meta" title={foot > 0 ? absolute(foot) : undefined}>
              {[item.withdrawn && 'Taken back', foot > 0 && agoPhrase(foot, now)].filter(Boolean).join(' · ')}
            </span>
          )}
        </div>
      )}
      {unCopied && (
        <p className="ca-thread-uncopied" role="alert">
          Couldn’t copy it.
        </p>
      )}
      {item.withdrawn && (
        <div className="ca-thread-askrow">
          <span>The turn was stopped before a reply, so the agent never saw this.</span>
          {onPutBack && (
            <button type="button" className="ca-btn ca-btn--secondary ca-btn--sm" onClick={onPutBack}>
              <Icon name="arrow-back-up" size={13} />
              <span>Put back in the box</span>
            </button>
          )}
        </div>
      )}
    </div>
  );
}

// The conversation's rows render again only when what they show changed, not with each board
// pushed or each frame of a reply streaming in. `stateOf` and `inBox` are kept while their answers
// are (SessionThread's `useCallback`s), so they're compared as they are.
const ToolLine = memoRow(ToolLineView);
const ToolRun = memoRow(ToolRunView, ['stateOf', 'inBox']);
const Said = memoRow(SaidView);

/** The reply a session is writing, at the conversation's end until its record has it (`active`
 *  while it's working or waits on you). It reads `reply` itself, so it's all that renders as the
 *  reply grows, at most once a frame, and has the view land as `onShown` says once the reply has
 *  laid out. A `memoRow` row, so the rest of the conversation rendering leaves it be. The call it's
 *  running before it writes anything shows on the working line instead (Working.tsx `RunningTool`),
 *  so its coming and going doesn't move the conversation. */
function WritingView({ reply, active, now, label, who, head, onMenu, onShown }: { reply: LiveReply; active: boolean; now: number; label?: string; who: string; head?: number; onMenu?: (items: MenuSpec) => void; onShown: () => void }) {
  const text = useSyncExternalStore(reply.subscribe, () => (active ? reply.get()?.text || null : null));
  useLayoutEffect(() => onShown(), [text, onShown]);
  const item = useMemo<TranscriptItem | null>(() => (text ? { at: now, kind: 'agent', text, failed: false, cursor: 0, n: 0 } : null), [text, now]);
  if (item) return <Said item={item} now={now} label={label} who={who} head={head} foot={now} onMenu={onMenu} />;
  return null;
}
const Writing = memoRow(WritingView);

/** What you wrote, as you wrote it but for its Markdown, which is drawn (a prompt an agent or a
 *  schedule wrote is mostly headings and lists), with the images you sent shown in place and files
 *  as chips. */
function YourText({ text }: { text: string }) {
  return (
    <div className="ca-thread-you">
      <Markdown text={text} written />
    </div>
  );
}

/** A prompt of yours that no row of a conversation holds (a side conversation's question,
 *  SideStrip.tsx): at the right in its bubble, as a prompt in the thread is. */
export function YourPrompt({ text, className }: { text: string; className?: string }) {
  return (
    <div className={cx('ca-thread-said', 'is-you', className)}>
      <YourText text={text} />
    </div>
  );
}

/** Your answers to questions the agent asked you, as you'd have said them: a line each, its
 *  question's header (the whole question on hover), else its words, then what you picked or wrote. */
function YourAnswers({ answers }: { answers: ReturnType<typeof answeredOf> }) {
  return (
    <div className="ca-thread-you ca-thread-answers">
      {answers.map((a) => (
        <div key={a.question} className="ca-thread-answered">
          {a.header ? (
            <Chip className="ca-thread-asked" title={a.question}>
              {a.header}
            </Chip>
          ) : (
            <span className="ca-thread-asked is-question">
              <Rich text={a.question} now={0} />
            </span>
          )}
          <span className="ca-thread-answer">
            <Rich text={a.answer} now={0} />
          </span>
        </div>
      ))}
    </div>
  );
}

/** What a message its harness holds until the turn ends says it is. */
/** What a message its harness holds says it waits for. */
const queuedState = (harness: Harness | null) => `Queued until ${heldUntil(harness)}`;

/** A queued message's key among the prompts. */
const queuedKey = (m: QueuedMessage) => `queued:${m.id}`;

/** Why a held message can't be edited here: its words can't be had (`heldWords`), or the box below
 *  is a side conversation's, which they'd only reach once it's put away. */
const uneditable = (words: string | null, aside: boolean) => (words == null ? 'Edit it where it was written: it has a paste or an image Codealong can’t bring back' : aside ? 'Edit once the side conversation is put away: the box below is its' : null);

/** A message of yours the session's record doesn't have yet, faint, saying where it is, and
 *  `action` after that. */
function NotYetSaid({ prompt, text, state, action, className, children }: { prompt: string; text: string; state: string; action?: ReactNode; className?: string; children?: ReactNode }) {
  return (
    <div className={cx('ca-thread-said', 'is-you', 'is-ahead', className)} data-prompt={prompt}>
      <span className="ca-sr">You</span>
      <YourText text={text} />
      <div className="ca-thread-meta">
        <span className="ca-meta">{state}</span>
        {action}
      </div>
      {children}
    </div>
  );
}

/** A message of yours on its way, one its harness holds until the turn ends, or one the session
 *  shows no sign of having taken. */
function Unsaid({ ahead, onOpen }: { ahead: Ahead; onOpen: () => void }) {
  const c = ahead.change;
  if (c.kind !== 'send') return null;
  const state = ahead.doneAt == null ? 'Sending…' : ahead.queued ? queuedState(harnessOfKey(c.key)) : ahead.unconfirmed ? 'Not in the session yet' : 'Sent';
  return (
    <NotYetSaid prompt={`ahead:${ahead.id}`} text={c.text} state={state} className={cx(ahead.doneAt == null && 'is-going', ahead.unconfirmed && 'is-unconfirmed')}>
      {ahead.unconfirmed && (
        <div className="ca-thread-askrow">
          <span>It went, but the session hasn’t shown it. It may not have reached it.</span>
          <button type="button" className="ca-btn ca-btn--secondary ca-btn--sm" onClick={onOpen}>
            <Icon name="arrow-up-right" size={13} />
            <span>Open to check</span>
          </button>
          <button type="button" className="ca-btn ca-btn--ghost ca-btn--sm" title="Stop showing this" onClick={() => dismiss(ahead.id)}>
            <Icon name="x" size={13} />
          </button>
        </div>
      )}
    </NotYetSaid>
  );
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
  /** While its agent works, a tip comes on the right of the line that says so now and then (Working.tsx). */
  tips?: boolean;
  /** Edit from here… on a prompt of yours (EditFrom.tsx), where the session's harness can fork
   *  from before one. Only a prompt with something of the agent's before it has it: a copy from
   *  before the first would have nothing in it. */
  onEdit?: (prompt: TranscriptItem) => void;
  /** Rewind to this question… on your answers to questions (EditFrom.tsx `RewindDialog`), where
   *  `onEdit` is offered: `answered` is the result of the call that asked `questions`. Not where
   *  the call isn't on a page read yet, whose questions the dialog would have none of. */
  onRewind?: (answered: TranscriptItem, questions: Question[]) => void;
}

export function SessionThread({ session: s, now, onOpen, fallback, machine, onLoaded, answeredBelow, run, onMenu, find, tips = false, onEdit, onRewind }: SessionThreadProps) {
  const [items, setItems] = useState<TranscriptItem[]>([]);
  // Whether a read has something on screen to keep while it's on its way, or once it fails.
  const shown = useLatest(items.length > 0);
  const [before, setBefore] = useState<number | null>(null);
  // `before` as soon as it's set, for laying out pages that must begin where the last ones did.
  const shownBefore = useRef<number | null>(null);
  const placeBefore = useCallback((at: number | null) => {
    shownBefore.current = at;
    setBefore(at);
  }, []);
  // Why the last read failed: shown in the conversation's place when there's nothing else to show.
  const [error, setError] = useState<string | null>(null);
  // That read, while no read since has worked, how many have failed, and the reads asked again
  // for it (`readAgain`).
  const failed = useRef<ReadFailed | null>(null);
  const [failures, setFailures] = useState(0);
  const [again, setAgain] = useState(0);
  const [loaded, setLoaded] = useState(false);
  const after = useRef(0);
  const loading = useRef(false);
  const scroller = useRef<HTMLDivElement>(null);
  // How the view should land after the next render: at the end, or where it was from the end.
  const anchor = useRef<{ kind: 'end' } | { kind: 'keep'; fromEnd: number } | null>(null);
  const atEnd = useRef(true);
  // Where the view was last put at the end. While it hasn't moved from there you're at the end,
  // whatever has taken room below since: a prompt's image can lay out, and the scroll that put
  // the view there be heard, before the image's load is.
  const endAt = useRef<number | null>(null);
  const heard = useRef<Heard>({ top: 0, height: 0, view: 0 });
  const toEnd = useCallback((el: HTMLElement) => {
    el.scrollTop = el.scrollHeight;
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
  const writes = useSyncExternalStore(reply.subscribe, () => active && !!reply.get()?.text);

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
  const [asked, setAsked] = useState(0);
  const [landed, setLanded] = useState(0);
  const current = landed === asked;
  const title = useLatest(s.title);
  const orchestratingNow = useLatest(!!s.orchestrator);
  useEffect(() => {
    const read = ++reading.current;
    const at = Date.now();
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
        anchor.current = { kind: 'end' };
        setError(null);
        setEarlier(null);
        setItems(p.items);
        placeBefore(p.before);
        after.current = p.after;
        setLanded(read);
        setLoaded(true);
        if (p.before != null && p.items[0]?.kind !== 'you') void lookBack(read, p.before);
      })
      .catch((e: unknown) => {
        if (read !== reading.current) return;
        loading.current = false;
        failed.current = { at, away: false, tried: failed.current?.tried ?? false };
        setFailures((n) => n + 1);
        setError(errorText(e));
        setLoaded(true);
        if (shown.current) reportNotice(failedNotice(notice, 'A conversation isn’t updating', `Couldn’t read “${title.current}” again; what was read before stays`, e));
      });
    // The prompt before the first page, read back a page at a time.
    const lookBack = async (read: number, at: number | null) => {
      for (let i = 0; i < LOOK_BACK && at != null; i++) {
        // Only a heading for the prompt before the first page; without it there's none.
        const p = await pageAt(s.key, at).catch(() => null);
        if (!p || read !== reading.current) return;
        // Skip an orchestrator's opening schedule prompt: Codealong sent it and foldQuietRuns
        // folds it away when its run found nothing, so pinning it from an earlier page would leave
        // a banner over a folded thread that clicking cannot reach.
        const you = [...p.items].reverse().find((it, rev) => it.kind === 'you' && !(orchestratingNow.current && p.before == null && rev === p.items.length - 1 && isScheduleStart(it)));
        if (you) return setEarlier(you);
        at = p.before;
      }
    };
  }, [s.key, s.continues, again, pageAt, placeBefore, shown, title, orchestratingNow]);

  // Where its machine stands, not its tag, which is another object with each board; and after
  // each failure, where it stood then.
  const online = machine?.online;
  const seen = machine?.lastSeen ?? null;
  useEffect(() => {
    if (!failed.current) return;
    const next = readAgain(failed.current, online === undefined ? undefined : { online, lastSeen: seen });
    failed.current = next.failed;
    if (next.again) setAgain((n) => n + 1);
  }, [failures, online, seen]);
  // A reload (reload.ts) reads it again from the start when the last read failed, and otherwise
  // what's new since (below), which leaves the view where it is.
  const reloads = useReloads();
  useEffect(() => {
    if (failed.current) setAgain((n) => n + 1);
  }, [reloads]);

  const loadOlder = useCallback(() => {
    if (loading.current || before == null || !current) return;
    loading.current = true;
    const read = reading.current;
    const el = scroller.current;
    const at = before;
    pageAt(s.key, at)
      .then((p) => {
        if (read !== reading.current) return;
        loading.current = false;
        readAhead.current.delete(at);
        anchor.current = { kind: 'keep', fromEnd: el ? el.scrollHeight - el.scrollTop : 0 };
        setItems((old) => [...p.items, ...old]);
        placeBefore(p.before);
      })
      .catch(() => {
        if (read === reading.current) loading.current = false;
        seeking.current = null;
      });
  }, [s.key, before, current, pageAt, placeBefore]);

  /** Lays out pages read back from where the ones shown begin, nearest first, in one go: the way
   *  back to what ⌘F found. Not while a page is on its way in, which would come in twice. */
  const show = useCallback(
    (pages: { at: number; page: TranscriptPage }[]) => {
      if (loading.current || pages.length === 0 || pages[0].at !== shownBefore.current) return false;
      const el = scroller.current;
      for (const { at } of pages) readAhead.current.delete(at);
      anchor.current = { kind: 'keep', fromEnd: el ? el.scrollHeight - el.scrollTop : 0 };
      setItems((old) => [...[...pages].reverse().flatMap((p) => p.page.items), ...old]);
      placeBefore(pages[pages.length - 1].page.before);
      return true;
    },
    [placeBefore],
  );

  // As the session goes on: what's new since the last read, and once a read lands, what came while
  // it was on its way. OpenCode rereads a message still streaming, so an item already here is
  // replaced by its place.
  useEffect(() => {
    const read = reading.current;
    if (!loaded || error || !current) return;
    let live = true;
    const notice = `conversation:${s.key}`;
    // Only the latest read says whether the conversation is updating: one a reload or the
    // session's going on asked again for after it says nothing, however it ends.
    const latest = () => live && read === reading.current;
    sessionNewer(s.key, after.current)
      .then((p) => {
        if (!latest()) return;
        clearNotice(notice);
        // After the record's read, which may have the message now. A question that waits
        // changes the status without a line written.
        askStream(s.key, () => live);
        if (p.items.length === 0) return;
        after.current = p.after;
        if (follows()) anchor.current = { kind: 'end' };
        const fresh = new Set(p.items.map((it) => it.cursor));
        setItems((old) => [...old.filter((it) => !fresh.has(it.cursor)), ...p.items]);
      })
      .catch((e: unknown) => latest() && reportNotice(failedNotice(notice, 'A conversation isn’t updating', `Couldn’t read what’s new in “${s.title}”; it’s asked again as the session goes on`, e)));
    return () => {
      live = false;
    };
  }, [s.lastActivity, s.status, s.title, loaded, error, current, s.key, askStream, follows, reloads]);

  /** Lands the view as `anchor` says, once what was read or written in has laid out: after the
   *  items here, and after the reply streaming in (`Writing`). */
  const place = useCallback(() => {
    const el = scroller.current;
    const a = anchor.current;
    if (!el || !a) return;
    anchor.current = null;
    if (a.kind === 'end') toEnd(el);
    else el.scrollTop = el.scrollHeight - a.fromEnd;
    // A first page too short to scroll can't be scrolled up to load more: load it now.
    if (el.scrollHeight <= el.clientHeight + NEAR_TOP) loadOlder();
  }, [loadOlder, toEnd]);
  useLayoutEffect(place, [items, place]);

  // A read that failed takes the conversation's place only when there's nothing of it to keep.
  const failedView = error !== null && items.length === 0;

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
      // The files a call sent you say what they grew by themselves (SentFiles.tsx `ThreadGrows`).
      if (!(img instanceof HTMLImageElement) || img.closest('.ca-thread-sent')) return;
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
    if (endAt.current != null && Math.abs(el.scrollTop - endAt.current) >= 1) endAt.current = null;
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
    if (before == null) return;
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
      if (dir < 0 && before != null) {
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
  const rows = useMemo(() => foldTurns(rawRows, { mode: toolDisplay, active: active || writes, undrawn }), [rawRows, toolDisplay, active, writes, undrawn]);
  // Runs go by what's drawn: a run's time under a dash that isn't would be lost.
  const headings = useMemo(() => headingsOf(folded.filter((it) => !undrawn(it))), [folded, undrawn]);
  const editable = useMemo(() => editablePrompts(items, before == null), [items, before]);
  // Your messages to it still on their way, less the ones its record has now.
  const ahead = useAhead();
  const sends = useMemo(() => ahead.filter((a) => a.change.kind === 'send' && a.change.key === s.key), [ahead, s.key]);
  const { showing: sent, found } = useMemo(() => inRecord(sends, items), [sends, items]);
  // What its harness holds until the turn ends, as the board lists it (the Codex app's queue),
  // which has it after a relaunch, and one sent from elsewhere too: one of yours it holds, by the
  // id its send went under, shows there rather than twice. One you sent into the turn from there
  // (Send now) shows as a message sent instead, and one you took out (Remove, Edit) not at all.
  const removals = useMemo(() => ahead.flatMap((a) => (a.change.kind === 'unqueue' && a.change.key === s.key ? [{ id: a.change.id, going: a.doneAt == null }] : [])), [ahead, s.key]);
  const queued = useMemo(() => {
    const steered = new Set(sends.flatMap((a) => (a.change.kind === 'send' && a.change.steers ? [a.change.steers] : [])));
    const removed = new Set(removals.map((r) => r.id));
    return (s.queued ?? []).filter((m) => !steered.has(m.id) && !removed.has(m.id));
  }, [s.queued, sends, removals]);
  // Why the last Send now, Edit or Remove on a held message didn't go through, by its id, with
  // the words an Edit was taking back.
  const [unheld, setUnheld] = useState<{ id: string; why: string; removing: boolean; words?: string } | null>(null);
  const steer = (m: QueuedMessage) => {
    setUnheld(null);
    steerAhead(s, m).catch((e: unknown) => setUnheld({ id: m.id, why: errorText(e), removing: false }));
  };
  const unqueue = (m: QueuedMessage) => {
    setUnheld(null);
    unqueueAhead(s, m).catch((e: unknown) => setUnheld({ id: m.id, why: errorText(e), removing: true }));
  };
  // It comes out as you start rather than changing where it's held once you're done: a turn takes
  // in what it holds as a step ends, which is often sooner than you'd finish. Its words go in the
  // box once it's out, so one the turn took first isn't there to send twice.
  const edit = (m: QueuedMessage, words: string) => {
    setUnheld(null);
    unqueueAhead(s, m).then(
      () => addToDraft(s.key, words),
      (e: unknown) => setUnheld({ id: m.id, why: errorText(e), removing: true, words }),
    );
  };
  // The box below is its side conversation's while one shows, and what's written for the session
  // waits behind it.
  const aside = useAside(s.key);
  // While one is being taken out, yours that were held stay out of sight too, since Claude Code
  // gives them all back and they go in again under new ids (`unqueueAhead`), and nothing else is
  // done to what's held until it's over.
  const removing = removals.some((r) => r.going);
  const showing = useMemo(() => {
    const held = new Set(queued.map((m) => m.id));
    return sent.filter((a) => a.queuedAs == null || (!held.has(a.queuedAs) && !removing));
  }, [sent, queued, removing]);
  // A reply streaming in starts a run of its own after yours on their way or another speaker, and
  // otherwise goes on with the agent's, whose time it then says under it (`headingsOf` `open`).
  const startsRun = showing.length > 0 || heads(headings.last, 'agent', now);
  const goesOn = writes && !startsRun;
  // Your prompts' words by key, for the pin: those read, the one before them, and yours on the way.
  const promptText = useMemo(() => {
    const words = new Map<string, string>();
    // A prompt that was only an image has no words of its own.
    const of = (text: string) => snippet(text, 1200) || 'Image';
    if (before != null && earlier) words.set(keyOf(earlier), of(earlier.text));
    for (const it of folded) if (it.kind === 'you') words.set(keyOf(it), of(it.text));
    for (const a of showing) if (a.change.kind === 'send') words.set(`ahead:${a.id}`, of(a.change.text));
    for (const m of queued) words.set(queuedKey(m), of(m.text));
    return words;
  }, [folded, before, earlier, showing, queued]);
  useLayoutEffect(pin, [items, loaded, promptText, earlier, before]);
  useEffect(() => {
    for (const id of found) delivered(id);
  }, [found]);
  // The working line, and its tip, keep you at the end as they come.
  const follow = useCallback(() => {
    const el = scroller.current;
    if (el && follows()) toEnd(el);
  }, [toEnd, follows]);
  // A message you just sent, or one queued, brings the view to the end, wherever you'd scrolled.
  const yours = showing.length + queued.length;
  const shownSends = useRef(0);
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && yours > shownSends.current) toEnd(el);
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
  const status = s.status;
  const stateOf = useCallback(
    (it: TranscriptItem): 'done' | 'running' | 'asks' | 'open' => {
      if (keyOf(it) !== pending || (status !== 'needs' && status !== 'working')) return 'done';
      return status === 'needs' ? 'asks' : 'running';
    },
    [pending, status],
  );
  // The call the box below shows, questions to answer or a call to allow, has no line here: the box
  // stands in its place at the conversation's end (questionsBox.ts).
  const shownBelow = useShownCall(s.key);
  const inBox = useCallback((it: TranscriptItem) => stateOf(it) === 'asks' && showsCall(shownBelow, it), [stateOf, shownBelow]);

  // A follow-up Codex offers (Markdown.tsx FollowUp) goes in the box below, where there is one, as
  // a prompt taken back does.
  const followUp = useCallback((prompt: string) => void putBack(s.key, `followup:${prompt}`, prompt, true), [s.key]);

  // ⌘F finds in it as in the rest of the window, and in its pages further back (ThreadFind.tsx).
  useThreadFind({ key: s.key, scroller, roots: FIND_IN, ready: loaded && current, read: reading.current, before, pageAt, show }, find);

  const renderRow = (r: ThreadRow): ReactNode => {
    if (r.kind === 'turn') return <TurnFoldView key={r.id} row={r} renderRow={renderRow} />;
    if (r.kind === 'tools') return <ToolRun key={keyOf(r.calls[0].item)} calls={r.calls} stateOf={stateOf} inBox={inBox} compact={compactTools} onOpen={askHere} />;
    if (r.kind === 'answers') {
      const rewind = onRewind && r.questions.length > 0 ? () => onRewind(r.result, r.questions) : undefined;
      const head = headings.headed.get(keyOf(r.result));
      const foot = headings.footed.get(keyOf(r.result));
      return <Said key={keyOf(r.result)} item={r.result} asked={r.questions} now={foot === undefined ? 0 : now} who="You" head={head} foot={foot} onMenu={onMenu} onEdit={rewind} />;
    }
    const it = r.item;
    if (it.kind === 'tool') return inBox(it) ? null : <ToolLine key={keyOf(it)} item={it} result={r.result} state={stateOf(it)} compact={compactTools} onOpen={askHere} />;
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
    const again = it.withdrawn && answeredBelow ? () => putBack(s.key, keyOf(it), it.text, true) : undefined;
    // What Codealong or another session sent says who sent it. Yours and the agent's
    // say nothing: your bubble says it's yours, and the header names its account.
    const label = it.kind === 'codealong' ? 'Codealong' : it.kind === 'peer' ? peerLabel(it) : undefined;
    const edit = onEdit && editable.has(keyOf(it)) ? () => onEdit(it) : undefined;
    const head = headings.headed.get(keyOf(it));
    // What's neither yours nor the agent's is a card (MessageCard.tsx): Codealong's own
    // message a line saying what it comes to, which opens to the whole, and another
    // session's who it's from and its first lines; when, as its heading would say it (a
    // record without a time goes by the one before). One its session took back shows
    // whole, saying so, with a way to put it back.
    const at = head || it.at;
    if (it.kind === 'codealong' && !it.withdrawn)
      return (
        <CodealongCard key={keyOf(it)} item={it} at={at} glance={it.glance} now={now}>
          <Said item={shown} result={r.result} now={0} who="Codealong" onMenu={onMenu} />
        </CodealongCard>
      );
    if (it.kind === 'peer' && !it.withdrawn)
      return (
        <PeerCard key={keyOf(it)} item={it} at={at} now={now} sessionKey={s.key}>
          <Said item={shown} result={r.result} now={0} who={peerLabel(it)} onMenu={onMenu} />
        </PeerCard>
      );
    // The clock only for one that ends a run, which says how long ago under it: the others
    // needn't render as it moves. A reply streaming in after it that goes on with its run
    // says when under it instead.
    const foot = goesOn && keyOf(it) === headings.open ? undefined : headings.footed.get(keyOf(it));
    return <Said key={keyOf(it)} item={shown} result={r.result} now={foot === undefined ? 0 : now} label={label} who={it.kind === 'you' ? 'You' : (label ?? s.account)} head={head} foot={foot} onPutBack={again} onMenu={onMenu} onEdit={edit} />;
  };

  if (failedView) {
    return (
      <div className="ca-thread is-fallback">
        <p className="ca-empty">{error}</p>
        {fallback}
      </div>
    );
  }
  return (
    <RunContext.Provider value={run ?? null}>
      <FollowUpContext.Provider value={answeredBelow ? followUp : null}>
        <ImagesFrom.Provider value={shortOf(s.key)}>
          <ThreadGrows.Provider value={grew}>
            <div className="ca-thread" ref={scroller} onScroll={onScroll}>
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
              {loaded && before != null && <div className="ca-thread-start">Loading earlier…</div>}
              {rows.map(renderRow)}
              {showing.map((a) => (
                <Unsaid key={a.id} ahead={a} onOpen={onOpen} />
              ))}
              <Writing
                reply={reply}
                active={active}
                now={now}
                label={s.status === 'working' ? 'Writing' : undefined}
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
              {loaded && s.status === 'working' && !s.stalledSince && (s.running || waitsInBackground(s) ? <Waiting session={s} onGrow={follow} /> : <Working session={s} tips={tips} reply={reply} pending={pending != null} onGrow={follow} />)}
              {/* Not for a reply that asks you something: its excerpt is the reply's own question
                  (board.rs `needs_your_answer`), which ends the conversation just above. Nor while
                  the box below shows a call, which says what this would: a harness can hold back
                  the call until it's answered (Claude Code writes a question to its record only
                  then), so the conversation has no line for the box to stand in for. */}
              {s.status === 'needs' && !pending && s.excerpt && !s.asks && !shownBelow && (
                <div className="ca-thread-tool is-asks">
                  <div className="ca-thread-askrow">
                    <span>
                      <Rich text={s.excerpt} now={now} />
                    </span>
                    {/* A question in its reply is answered in the box below; a helper that waits before
                        it starts, on its line under the title, not where this session runs;
                        anything else where it runs. */}
                    {!s.asks && !answeredBelow && needOf(s) !== 'start' && (
                      <button type="button" className="ca-btn ca-btn--secondary ca-btn--sm" onClick={onOpen}>
                        <Icon name="arrow-up-right" size={13} />
                        <span>Open to answer</span>
                      </button>
                    )}
                  </div>
                </div>
              )}
              {/* After the turn that's running, which they wait on. */}
              {queued.map((m) => {
                const words = heldWords(sends, m);
                const noEdit = uneditable(words, aside);
                return (
                  <NotYetSaid
                    key={queuedKey(m)}
                    prompt={queuedKey(m)}
                    text={m.text}
                    state={queuedState(s.harness)}
                    // While the turn would take it sooner, as Steer beside it in the Codex app does,
                    // and Claude Code's send-now key under it in its terminal; Remove, as the trash
                    // beside it in the Codex app, while keys reach Claude Code's box; and Edit, as ↑
                    // there, where there's a box below for it to go to.
                    action={
                      s.steerable && (
                        <span className="ca-thread-heldacts">
                          <Button variant="ghost" size="sm" icon="bolt" className="ca-thread-sendnow" title={sendsHeldNow(s.harness)} aria-label="Send now" disabled={removing} onClick={() => steer(m)} />
                          {answeredBelow && <Button variant="ghost" size="sm" icon="pencil" className="ca-thread-editheld" title={noEdit ?? editsHeld(s.harness)} aria-label="Edit" disabled={removing || noEdit != null} onClick={() => words != null && edit(m, words)} />}
                          <Button variant="ghost" size="sm" icon="trash" className="ca-thread-unqueue" title={removesHeld(s.harness)} aria-label="Remove" disabled={removing} onClick={() => unqueue(m)} />
                        </span>
                      )
                    }
                  >
                    {unheld?.id === m.id && (
                      <div className="ca-thread-askrow" role="alert">
                        <span>{unheld.why}</span>
                      </div>
                    )}
                  </NotYetSaid>
                );
              })}
              {/* Why one taken out didn't come out cleanly, where it's no longer held to say it
                  under; the words of one you were editing are still yours to write again. */}
              {unheld?.removing && !queued.some((m) => m.id === unheld.id) && (
                <div className="ca-thread-askrow" role="alert">
                  <span>{unheld.why}</span>
                  {unheld.words != null && !aside && (
                    <Button
                      size="sm"
                      icon="pencil"
                      onClick={() => {
                        addToDraft(s.key, unheld.words ?? '');
                        setUnheld(null);
                      }}
                    >
                      Put in the box
                    </Button>
                  )}
                  <button type="button" className="ca-btn ca-btn--ghost ca-btn--sm" title="Stop showing this" onClick={() => setUnheld(null)}>
                    <Icon name="x" size={13} />
                  </button>
                </div>
              )}
            </div>
          </ThreadGrows.Provider>
        </ImagesFrom.Provider>
      </FollowUpContext.Provider>
    </RunContext.Provider>
  );
}
