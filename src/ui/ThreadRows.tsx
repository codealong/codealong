// The row renderers of a session's conversation (SessionThread.tsx): individual tool calls,
// folded tool runs, collapsed turn folds, messages said by you or the agent (or commands you ran
// and your answers to questions), live streaming replies, and outgoing/queued prompts.

import { createContext, Fragment, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from 'react';
import { sessionToolOutput } from '../api';
import { dismiss, sentAs, type Ahead } from '../ahead';
import type { Brief } from '../briefs';
import { callLine, fileLine, phrasesOf, runsSubagent, type CallLine } from '../callLine';
import { selectedForMenu, type MenuAction, type MenuSpec } from '../contextMenu';
import { useLooked } from '../fileLooks';
import { absolute, agoPhrase, duration } from '../format';
import { harnessOfKey, heldUntil } from '../harness';
import type { Found } from '../inRecord';
import { LiveReply, recordHas } from '../liveReply';
import { placeNotes, type ThreadNote } from '../sessionComments';
import { plainOf, shownText } from '../threadFind';
import { callFailed, itemKey as keyOf, summarizeTools, turnFoldLabel, turnMatchesFind, type ThreadRow, type ToolCall } from '../turnFolds';
import type { Answers, Harness, Question, QueuedMessage, ToolOutput, TranscriptItem } from '../types';
import { errorText } from '../report';
import { says } from '../windowFind';
import { ItemAt } from './awayPictures';
import { CodeBlock } from './CopyButton';
import { isTeammateKey } from '../teammates';
import { DescriptionView, ImagesFrom } from './DescriptionEditor';
import { FileWhy, useNamedFileActions } from './fileActions';
import { Link, linked, Markdown, MarkdownLine } from './Markdown';
import { memoRow } from './memoRow';
import { BriefCard, CodealongCard, PeerCard, peerLabel } from './MessageCard';
import { Button, Chip, cx, Icon, Rich, StatusGlyph } from './primitives';
import { answeredOf, QuestionList } from './QuestionList';
import { NamesAt, useFilesFrom, type NamedFile } from './filePreview/filesHere';
import { SentFiles, ThreadGrows } from './SentFiles';
import { FindContext } from './WindowFind';

/** Marks an element for a moment with a class whose animation shows it, again if it's marked. */
export function flash(el: HTMLElement, mark: string) {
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
  if (runsSubagent(name)) return 'sparkles';
  if (/artifact/.test(name)) return 'world';
  return 'bolt';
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

/** Per-thread on-demand loader and cache for clipped tool outputs (`SessionThread.tsx`). */
export interface ToolOutputLoader {
  get: (cursor: number, n: number) => ToolOutput | undefined;
  load: (cursor: number, n: number) => Promise<ToolOutput>;
}
export const ThreadToolOutput = createContext<ToolOutputLoader | null>(null);

/** Per-session cache and deduplicated loader for clipped tool outputs fetched on demand. */
export function useToolOutputLoader(sessionKey: string): ToolOutputLoader {
  const cached = useRef(new Map<string, ToolOutput>());
  const inflight = useRef(new Map<string, Promise<ToolOutput>>());
  useEffect(() => {
    cached.current.clear();
    inflight.current.clear();
  }, [sessionKey]);
  return useMemo<ToolOutputLoader>(
    () => ({
      get: (cursor, n) => cached.current.get(`${sessionKey}:${cursor}:${n}`),
      load: (cursor, n) => {
        const k = `${sessionKey}:${cursor}:${n}`;
        const hit = cached.current.get(k);
        if (hit) return Promise.resolve(hit);
        const pendingReq = inflight.current.get(k);
        if (pendingReq) return pendingReq;
        const req = sessionToolOutput(sessionKey, cursor, n)
          .then((res) => {
            cached.current.set(k, res);
            return res;
          })
          .finally(() => {
            inflight.current.delete(k);
          });
        inflight.current.set(k, req);
        return req;
      },
    }),
    [sessionKey],
  );
}

/** Skip URL linkifying on very large outputs to keep rendering responsive. */
const LINKIFY_MAX = 200_000;
/** Length or line count above which a tool output offers an Expand height / Shorter toggle. */
const TALL_TOGGLE_MIN = 1500;
const TALL_TOGGLE_LINES = 14;

function isTallOutput(text: string): boolean {
  if (text.length > TALL_TOGGLE_MIN) return true;
  let lines = 0;
  for (let i = 0; i < text.length; i++) {
    if (text.charCodeAt(i) === 10 && ++lines >= TALL_TOGGLE_LINES) return true;
  }
  return false;
}

function formatOutputSize(chars: number): string {
  if (chars < 1000) return `${chars} chars`;
  const kb = chars / 1024;
  return kb >= 100 ? `${Math.round(kb)} KB` : `${kb.toFixed(1).replace(/\.0$/, '')} KB`;
}

/** A tool call's (or `!` command's) output block. When the page clipped it (`outputClipped`) and
 *  `auto` is true (a tool call the user just expanded), fetches the full output on demand while
 *  showing the head + tail preview immediately so there is no blank flash. When `auto` is false
 *  (an inline `!` command always visible in the thread), offers a button to load it on click. */
function ToolOutputBlock({ item, failed, auto, linkify = true }: { item: TranscriptItem; failed: boolean; auto: boolean; linkify?: boolean }) {
  const loader = useContext(ThreadToolOutput);
  const clippedOnPage = !!item.outputClipped && !!loader;
  const [loaded, setLoaded] = useState<ToolOutput | null>(() => (clippedOnPage ? (loader.get(item.cursor, item.n) ?? null) : null));
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [tall, setTall] = useState(false);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const fetchFull = useCallback(() => {
    if (!loader) return;
    setLoading(true);
    setError(null);
    loader.load(item.cursor, item.n).then(
      (res) => {
        if (!mounted.current) return;
        setLoaded(res);
        setLoading(false);
      },
      (err: unknown) => {
        if (!mounted.current) return;
        setError(errorText(err));
        setLoading(false);
      },
    );
  }, [loader, item.cursor, item.n]);

  useEffect(() => {
    if (!auto || !clippedOnPage || loaded) return;
    fetchFull();
  }, [auto, clippedOnPage, loaded, fetchFull]);

  const text = loaded?.output ?? item.output ?? '';
  const body = useMemo(() => (linkify && text.length <= LINKIFY_MAX ? linked(text) : undefined), [linkify, text]);
  if (!text) return null;
  const showHeightToggle = isTallOutput(text);
  const status = loading ? (
    <span>Loading full output…</span>
  ) : error ? (
    <>
      <span>Couldn’t load full output: {error}</span>
      <button type="button" className="ca-thread-outbtn" onClick={fetchFull}>
        Retry
      </button>
    </>
  ) : loaded?.clipped ? (
    <span>Showing first and last 512 KB (output exceeds 1 MB).</span>
  ) : !auto && clippedOnPage && !loaded ? (
    <button type="button" className="ca-thread-outbtn" onClick={fetchFull}>
      Show full output
    </button>
  ) : loaded ? (
    <span>Full output · {formatOutputSize(text.length)}</span>
  ) : null;

  return (
    <div className="ca-thread-outwrap">
      <CodeBlock text={text} className={cx('ca-thread-out', failed && 'is-failed', tall && 'is-tall')}>
        {body}
      </CodeBlock>
      {(status || showHeightToggle) && (
        <div className="ca-meta ca-thread-outmeta">
          <span className="ca-thread-outstatus">{status}</span>
          {showHeightToggle && (
            <button type="button" className="ca-thread-outbtn" onClick={() => setTall((v) => !v)}>
              {tall ? 'Shorter' : 'Expand height'}
            </button>
          )}
        </div>
      )}
    </div>
  );
}

/** How a call shows (SessionThread `callState`): finished, running, waiting on you to allow it,
 *  or the last call of a turn that ended without its result (`unrun`). */
export type CallState = 'done' | 'running' | 'asks' | 'open' | 'unrun';

/** The file a call worked on, for its name to open, asked of its machine by the call's place in the
 *  conversation. Here, one the record names is there to open or says why it isn't. */
function useToolFile({ file: path, cursor, n }: TranscriptItem) {
  const away = useContext(ImagesFrom);
  const at = useMemo(() => (path && away ? { cursor, n, path } : null), [path, away, cursor, n]);
  const from = useFilesFrom();
  const entry = useLooked(at ? (from?.from ?? null) : null, at);
  const file: NamedFile | null = !path ? null : !away ? { at: { cursor: 0, n: 0, path }, kind: 'file', path, away: false } : at && entry?.kind === 'file' ? { at, kind: 'file', path: entry.path, entry, away: true } : null;
  return { file, ...useNamedFileActions(file, null) };
}

/** What a call's line says (callLine.ts): a command by what its agent said it's for, with the
 *  command after it, or in its place what went wrong. */
function CallWords({ line: { words, command, wrong, about } }: { line: CallLine }) {
  if (about)
    return (
      <>
        <span className="ca-thread-toolabout">
          <Rich text={words} now={0} />
        </span>{' '}
        {wrong ? <span className="ca-thread-toolwhy">{wrong}</span> : command && <code className="ca-thread-toolcmd">{command}</code>}
      </>
    );
  if (!command) return <Rich text={words} now={0} />;
  return (
    <>
      {words}
      <code className="ca-ic">{command}</code>
    </>
  );
}

/** Where a call stands, at the end of its line. In a compact list its mark at the line's start
 *  says it's running or went wrong, so the end only says the code it exited with. */
function CallStatus({ state, failed, code, finished, compact }: { state: CallState; failed: boolean; code: string | null; finished: boolean; compact: boolean }) {
  if (state === 'running') return compact ? null : <StatusGlyph status="working" size={11} />;
  if (state === 'asks') return <span className="ca-thread-asks">Waiting for you</span>;
  if (state === 'unrun')
    return (
      <span className="ca-meta ca-thread-unrun" title="Its turn ended before this call ran or finished">
        No result
      </span>
    );
  if (failed && compact) return code ? <span className="ca-meta ca-thread-exit">exit {code}</span> : null;
  if (failed) return <Icon name="x" size={12} stroke={2.25} title="Failed" />;
  return !compact && finished ? <Icon name="check" size={12} stroke={2.25} title="Done" /> : null;
}

/** The mark a call's line starts with: what kind of call it is, or in a compact list that it's
 *  running or went wrong. */
function callGlyph(item: TranscriptItem, state: CallState, failed: boolean, compact: boolean) {
  if (compact && state === 'running') return <StatusGlyph status="working" size={12} />;
  if (compact && failed && state === 'done') return <Icon name="x" size={13} stroke={2.25} title="Failed" />;
  return <Icon name={item.questions?.length ? 'help' : item.sent ? 'paperclip' : toolIcon(item.text)} size={13} />;
}

function ToolLineView({ item, result, state, compact = false, onOpen }: { item: TranscriptItem; result?: TranscriptItem; state: CallState; compact?: boolean; onOpen?: () => void }) {
  const questions = item.questions?.length ? item.questions : null;
  // Questions it waits on you for show without a click, unless the reply area below shows them.
  const [open, setOpen] = useState(!!questions && state === 'asks' && !!onOpen);
  const outputItem = item.output != null ? item : result?.output != null ? result : undefined;
  const output = outputItem?.output;
  const failed = item.failed || !!result?.failed;
  const line = useMemo(() => callLine(item, result), [item, result]);
  const detail = questions || item.input || output;
  const link = item.link ?? result?.link;
  // The file it read or changed, by its name in the line, which opens it on a click and offers
  // its menu on a right-click (fileActions.tsx). One on another machine does once that machine has
  // said it's there, and until then, or from before it could, it's only named.
  const files = useToolFile(item);
  const { file } = files;
  const named = item.file && !questions ? fileLine(item, item.file) : null;
  const glyph = callGlyph(item, state, failed, compact);
  const status = <CallStatus state={state} failed={failed} code={line.code} finished={!!result || item.output != null} compact={compact} />;
  const chevron = detail && <Icon name={open ? 'chevron-down' : 'chevron-right'} size={12} className="ca-thread-toolchev" />;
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
  if (item.sent && presentsFiles(item, result, state)) return <SentFiles sent={item.sent} cursor={item.cursor} n={item.n} at={item.at} />;
  return (
    <div className={cx('ca-thread-tool', compact && 'is-compact', open && 'is-open', failed && 'is-failed', state === 'asks' && 'is-asks', state === 'running' && 'is-running')}>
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
                title={`Open ${file.path}`}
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
          <span className={cx('ca-thread-toollabel', !!item.about && 'is-about')}>
            {named ? parts(<code className="ca-ic">{named.name}</code>) : questions ? <MarkdownLine text={questionsLine(questions)} /> : <CallWords line={line} />}
          </span>
          {status}
          {chevron}
        </button>
      )}
      <FileWhy why={files.why} />
      {link && <MadeLine link={link} />}
      {files.dialog}
      {link && item.sent && <SentFiles sent={item.sent} cursor={item.cursor} n={item.n} at={item.at} />}
      {state === 'asks' && onOpen && (
        <div className="ca-thread-askrow">
          <span>{questions ? 'It’s asking you.' : 'It’s waiting for your approval.'}</span>
          <Button size="sm" icon="arrow-up-right" onClick={onOpen}>
            Open to answer
          </Button>
        </div>
      )}
      {open && questions && (
        <div className="ca-thread-tooldetail">
          <QuestionList questions={questions} answers={result?.answers} />
          {/* Declined, or refused: why, from its result. Answered, the picks above say it all. */}
          {failed && outputItem && <ToolOutputBlock item={outputItem} failed auto linkify={false} />}
        </div>
      )}
      {open && !questions && (
        <div className="ca-thread-tooldetail">
          {item.input && <CodeBlock text={item.input} className="ca-thread-in" run={item.shell && state !== 'asks' ? { folder: item.cwd ?? undefined } : undefined} />}
          {outputItem && <ToolOutputBlock item={outputItem} failed={failed} auto />}
        </div>
      )}
    </div>
  );
}

/** The line a compact run folds into: what its calls did, in the agent's own words for them
 *  (callLine.ts `phrasesOf`), how many failed and how many there are. Opened, the calls under it
 *  say what they did. A run whose commands don't say what they're for has its count to say. */
function CompactRunHead({ calls, open, onToggle }: { calls: ToolCall[]; open: boolean; onToggle: () => void }) {
  const phrases = useMemo(() => phrasesOf(calls), [calls]);
  const failed = calls.filter(callFailed).length;
  const count = `${calls.length} ${calls.length === 1 ? 'step' : 'steps'}`;
  return (
    <button type="button" className="ca-thread-runhead is-compact" aria-expanded={open} onClick={onToggle}>
      <Icon name={open ? 'chevron-down' : 'chevron-right'} size={12} className="ca-thread-runchev" />
      {phrases.length === 0 ? (
        <span className="ca-thread-runlabel">{summarizeTools(calls)}</span>
      ) : open ? (
        <span className="ca-thread-runlabel">{count}</span>
      ) : (
        <>
          <span className="ca-thread-runlabel">
            {phrases.map((p, i) => (
              <Fragment key={i}>
                {i > 0 && <span className="ca-thread-rundot"> · </span>}
                <Rich text={p} now={0} />
              </Fragment>
            ))}
          </span>
          <span className="ca-thread-runcount" title={count}>
            {failed > 0 && `${failed} failed · `}
            {calls.length}
          </span>
        </>
      )}
    </button>
  );
}

function ToolRunView({ calls, stateOf, inBox, compact = false, onOpen }: { calls: ToolCall[]; stateOf: (it: TranscriptItem) => CallState; inBox: (it: TranscriptItem) => boolean; compact?: boolean; onOpen?: () => void }) {
  // Folded until you open it, or while ⌘F finds one of the calls it folds away; a click says
  // which from then on.
  const [opened, setOpen] = useState<boolean | null>(null);
  const last = calls[calls.length - 1];
  const lastState = stateOf(last.item);
  // In compact / folded modes, a finished run is one line saying what its calls did; only a call
  // running, waiting on you, or left without its result as its turn ended stays exposed
  // underneath it, rather than be counted among what ran.
  const exposeLast = !compact || lastState === 'running' || lastState === 'asks' || lastState === 'unrun';
  const folded = useMemo(() => (exposeLast ? calls.slice(0, -1) : calls), [calls, exposeLast]);
  const finding = useContext(FindContext);
  const open = opened ?? (!!finding && folded.some((c) => says(finding, shownText(c.item, c.result))));
  const names = [...new Set(folded.map((c) => c.item.text.split(' · ')[0]))].slice(0, 4).join(', ');
  const failed = folded.filter(callFailed).length;
  return (
    <div className={cx('ca-thread-run', compact && 'is-compact')}>
      {compact ? (
        <CompactRunHead calls={folded} open={open} onToggle={() => setOpen(!open)} />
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

/** A row of calls, and `at`, when what they follow was said, where that goes under them rather than
 *  under the words (turnFolds.ts `feetOf`). */
export function WithWhen({ at, now, children }: { at: number | undefined; now: number; children: ReactNode }) {
  return (
    <>
      {children}
      {at !== undefined && at > 0 && (
        <div className="ca-thread-meta is-under">
          <span className="ca-meta" title={absolute(at)}>
            {agoPhrase(at, now)}
          </span>
        </div>
      )}
    </>
  );
}

/** A completed turn's intermediate work collapsed into one quiet "Worked for …" row (or hidden in
 *  zen mode until ⌘F matches something inside it). */
export function TurnFoldView({ row, renderRow }: { row: Extract<ThreadRow, { kind: 'turn' }>; renderRow: (r: ThreadRow) => ReactNode }) {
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

/** The files a call presented, in the place of its line: what it said of them says it all. One
 *  still running, waiting for you or gone wrong, or that made a page too, keeps its line (`ToolLineView`). */
export const presentsFiles = (item: TranscriptItem, result: TranscriptItem | undefined, state: CallState): boolean => !!item.sent && state === 'done' && !item.failed && !result?.failed && !item.link && !result?.link;

/** A prompt's words: a teammate's has its pictures asked for by where it is, as a reply's are. */
function Prompt({ item, children }: { item: TranscriptItem; children: ReactNode }) {
  if (!isTeammateKey(useContext(ImagesFrom) ?? '')) return children;
  return (
    <Placed cursor={item.cursor} n={item.n}>
      {children}
    </Placed>
  );
}

/** Where something said sits in its conversation, for the pictures and paths in it to be asked for by. */
export function Placed({ cursor, n, children }: { cursor: number; n: number; children: ReactNode }) {
  const at = useMemo(() => ({ cursor, n }), [cursor, n]);
  // One still being written has no place yet to name anything from, nor anything in the record.
  const names = useMemo(() => (path: string) => (cursor > 0 || n > 0 ? { cursor, n, path } : null), [cursor, n]);
  const away = useContext(ImagesFrom);
  return (
    <ItemAt.Provider value={at}>
      <NamesAt.Provider value={away ? names : null}>{children}</NamesAt.Provider>
    </ItemAt.Provider>
  );
}

/** A message's words, drawn as whose they are: a command you ran, your answers to questions
 *  (`answers`), a prompt of yours in its bubble, or what an agent, Codealong or a `brief` says. */
function SaidWords({ item, result, answers, brief }: { item: TranscriptItem; result?: TranscriptItem; answers: ReturnType<typeof answeredOf> | null; brief: boolean }) {
  if (item.kind === 'you' && item.input != null) return <RanCommand item={item} result={result} />;
  if (answers) return <YourAnswers answers={answers} />;
  if (brief)
    return (
      <Prompt item={item}>
        <Markdown text={item.text} className="ca-thread-brief" written />
      </Prompt>
    );
  if (item.kind === 'agent' && item.failed)
    return (
      <div className="ca-thread-error">
        <Icon name="alert" size={13} />
        <span>
          <Rich text={item.text} now={0} />
        </span>
      </div>
    );
  switch (item.kind) {
    case 'you':
      return (
        <>
          <Prompt item={item}>
            <YourText text={item.text} />
          </Prompt>
          {item.link && <MadeLine link={item.link} />}
        </>
      );
    case 'codealong':
      // Its files (a review handed back) open as yours do.
      return (
        <div className="ca-thread-codealong">
          <DescriptionView text={item.text} />
        </div>
      );
    case 'peer':
      // Its card cuts a long one to its first lines (MessageCard.tsx).
      return (
        <div className="ca-thread-peer">
          <Markdown text={item.text} className="ca-thread-agent" />
        </div>
      );
    default:
      // Its pictures and the files it names, of a session on another machine, are asked for by
      // where it is.
      return (
        <Placed cursor={item.cursor} n={item.n}>
          <Markdown text={item.text} className="ca-thread-agent" />
        </Placed>
      );
  }
}

/** Something said: yours or the agent's, who said it ahead of it where it starts a run of them
 *  (`head`), and when under it where it ends one (`foot`, the time it was said, 0 when none was),
 *  with what's said of it (`label`: who sent it, Writing). A command you ran in the session's shell with `!` shows as the command, which can run
 *  again, and what it printed (`result`). A right-click gives `onMenu` Copy for what you'd
 *  selected and Copy message for the message as it was written, markdown and all, which marks
 *  the message for a moment once it's copied, then Fork from here or Rewind to this question
 *  (`action`). A command has its own Copy. A reply that went to you elsewhere has an
 *  edge that says so. A `brief`, a prompt of the record's you didn't write (briefs.ts), is its
 *  card's body: no bubble, and none of the prompts ⌘⇧↑ goes to or the top pins. */
function SaidView({ item, result, asked, now, label, who, head, foot, toYou, brief = false, onPutBack, onMenu, action, sent }: { item: TranscriptItem; result?: TranscriptItem; asked?: Question[]; now: number; label?: string; who: string; head?: number; foot?: number; toYou?: boolean; brief?: boolean; onPutBack?: () => void; onMenu?: (items: MenuSpec) => void; action?: MenuAction; sent?: SentState }) {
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
    if (action) items.push('separator', action);
    if (items.length === 0) return;
    e.preventDefault();
    onMenu(items);
  };
  return (
    <div className={cx('ca-thread-said', brief ? 'is-brief' : answers ? 'is-you' : `is-${item.kind}`, item.withdrawn && 'is-withdrawn', toYou && 'is-to-you', sent?.className)} data-prompt={sent ? sent.prompt : item.kind === 'you' && !brief ? keyOf(item) : undefined} title={toYou ? 'Said to you in the conversation' : undefined} onContextMenu={menu}>
      {/* Who said it, out of sight but for a screen reader, ahead of it: a label under it (who sent
          it, Writing) comes only after it's been read. */}
      {head !== undefined && <span className="ca-sr">{who}</span>}
      <SaidWords item={item} result={result} answers={answers} brief={brief} />
      {/* When, under it, and what's said of it: who sent it where that's said, Writing while it's
          being written, Taken back. */}
      {(sent || label || (foot !== undefined && (foot > 0 || item.withdrawn))) && (
        <div className="ca-thread-meta">
          {sent && <span className="ca-meta">{sent.says}</span>}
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
      {sent?.check}
      {unCopied && (
        <p className="ca-thread-uncopied" role="alert">
          Couldn’t copy it.
        </p>
      )}
      {item.withdrawn && (
        <div className="ca-thread-askrow">
          <span>The turn was stopped before a reply, so the agent never saw this.</span>
          {onPutBack && (
            <Button size="sm" icon="arrow-back-up" onClick={onPutBack}>
              Put back in the box
            </Button>
          )}
        </div>
      )}
    </div>
  );
}

// The conversation's rows render again only when what they show changed, not with each board
// pushed or each frame of a reply streaming in. `stateOf` and `inBox` are kept while their answers
// are (SessionThread's `useCallback`s), so they're compared as they are.
export const ToolLine = memoRow(ToolLineView);
export const ToolRun = memoRow(ToolRunView, ['stateOf', 'inBox']);
export const Said = memoRow(SaidView);

/** The reply a session is writing, at the conversation's end until its record has it (`active`
 *  while it's working or waits on you), after what left it before the thread had the record's
 *  copy (liveReply.ts `Left`). Neither shows once the record's words have it (`recorded`,
 *  liveReply.ts `recordedOf`), which a call or a prompt after it can follow. It reads `reply` itself, so it's
 *  all that renders as the reply grows, at most once a frame, and has the view land as `onShown`
 *  says once the reply has laid out. A `memoRow` row, so the rest of the conversation rendering
 *  leaves it be. The call it's running before it writes anything shows on the working line instead
 *  (Working.tsx `RunningTool`), so its coming and going doesn't move the conversation. */
function WritingView({ reply, active, recorded, now, label, who, head, onMenu, onShown }: { reply: LiveReply; active: boolean; recorded: readonly string[]; now: number; label?: string; who: string; head?: number; onMenu?: (items: MenuSpec) => void; onShown: () => void }) {
  const text = useSyncExternalStore(reply.subscribe, () => reply.writing(active, recorded));
  const left = useSyncExternalStore(reply.subscribe, reply.getLeft);
  // Not twice, where the stream came back to one.
  const kept = useMemo(() => left.filter((l) => l.text !== text && !recordHas(l.text, recorded)), [left, recorded, text]);
  useLayoutEffect(() => onShown(), [text, kept, onShown]);
  const item = useMemo<TranscriptItem | null>(() => (text ? said(text, now) : null), [text, now]);
  return (
    <>
      {kept.map((l, i) => (
        // When, under the last of them, while nothing comes after it.
        <Said key={`left:${l.id}`} item={said(l.text, now)} now={now} who={who} head={i === 0 ? head : undefined} foot={!item && i === kept.length - 1 ? now : undefined} onMenu={onMenu} />
      ))}
      {item && <Said item={item} now={now} label={label} who={who} head={kept.length === 0 ? head : undefined} foot={now} onMenu={onMenu} />}
    </>
  );
}
export const Writing = memoRow(WritingView);

/** The agent's words as a row of its own, said `at`, before its record has them. */
const said = (text: string, at: number): TranscriptItem => ({ at, kind: 'agent', text, failed: false, cursor: 0, n: 0 });

/** A command you ran in the session's shell with `!` or in Codealong's terminal: the command as
 *  typed (led by `!`), its output underneath with links clickable and failure styling when non-zero,
 *  and a quiet status note when it failed, printed nothing, or was truncated. */
function RanCommand({ item, result }: { item: TranscriptItem; result?: TranscriptItem }) {
  const failed = !!result?.failed;
  return (
    <div className="ca-thread-ran">
      {/* As typed in the session's box, led by its `!`. */}
      <CodeBlock text={`! ${item.input ?? ''}`} className="ca-thread-in" run={item.shell ? { folder: item.cwd ?? undefined, session: true } : undefined} />
      {result?.output && <ToolOutputBlock item={result} failed={failed} auto={false} />}
      {result?.text && <div className={cx('ca-meta ca-thread-ranmeta', failed && 'is-failed')}>{result.text}</div>}
    </div>
  );
}

/** Answers as they're given, one of them or several to a question, as a record lists them. */
const givenLists = (answers: Answers): Record<string, string[]> => Object.fromEntries(Object.entries(answers).map(([q, a]) => [q, [a].flat()]));

/** What you wrote, as you wrote it but for its Markdown, which is drawn (a prompt an agent or a
 *  schedule wrote is mostly headings and lists), with the images you sent shown in place and files
 *  as chips. */
export function YourText({ text }: { text: string }) {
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
 *  question's header (the whole question on hover), else its words as the questions box draws
 *  them (Markdown), then what you picked or wrote. */
function YourAnswers({ answers }: { answers: ReturnType<typeof answeredOf> }) {
  return (
    <div className="ca-thread-you ca-thread-answers">
      {answers.map((a) => (
        <div key={a.question} className="ca-thread-answered">
          {a.header ? (
            <Chip className="ca-thread-asked" title={plainOf(a.question)}>
              {a.header}
            </Chip>
          ) : (
            <Markdown text={a.question} className="ca-thread-asked is-question" />
          )}
          <span className="ca-thread-answer">
            <Rich text={a.answer} now={0} />
          </span>
        </div>
      ))}
    </div>
  );
}

/** How long a held message has waited, said beside Queued so one held for hours (a PR's news whose
 *  checks have passed since) doesn't look as fresh as one held a second: `6m`, `1h 57m`, as long
 *  as running work goes (`duration`), and nothing in its first minute, which that would only call
 *  `<1m`. */
export function queuedFor(at: number, now: number): string | null {
  return at > 0 && now - at >= 60_000 ? duration(at, now) : null;
}

/** What a message its harness holds says it waits for, and since `at` how long (`queuedFor`). */
export function queuedState(harness: Harness | null, at = 0, now = 0): string {
  const waited = queuedFor(at, now);
  return waited ? `Queued ${waited}, until ${heldUntil(harness)}` : `Queued until ${heldUntil(harness)}`;
}

/** Queued, and how long (`queuedFor`), where a card says it in place of when. */
export function queuedWord(at: number, now: number): string {
  const waited = queuedFor(at, now);
  return waited ? `Queued ${waited}` : 'Queued';
}

/** A queued message's key among the prompts. */
export const queuedKey = (m: QueuedMessage) => `queued:${m.id}`;

/** A message its session holds that isn't yours, as the conversation shows it once it goes in:
 *  Codealong's own (engine glance.rs `mark_held`), or another session's (send.rs `mark_queued`);
 *  null for one of yours. */
export function heldItem(m: QueuedMessage): TranscriptItem | null {
  if (m.own) return { at: m.at, kind: 'codealong', text: m.own.said, glance: m.own.glance, failed: false, cursor: 0, n: 0 };
  if (m.said == null) return null;
  return { at: m.at, kind: 'peer', text: m.said, from: m.from, fromKey: m.fromKey, fromSide: m.fromSide, fyi: m.fyi, failed: false, cursor: 0, n: 0 };
}

/** A message that isn't yours nor the agent's as its card (MessageCard.tsx): Codealong's own,
 *  another session's, or the `brief` its session was started with. One its session still holds
 *  (`heldItem`) is the card it will be once it goes in, with `side` saying where it is (Queued,
 *  Sending…) and what can be done with it: a PR's news its session held showed as a bubble of
 *  yours (2026-12-05). */
export function SentCard({ item, brief, at, now, sessionKey, side, onMenu, action }: { item: TranscriptItem; brief?: Brief; at: number; now: number; sessionKey?: string; side?: ReactNode; onMenu?: (spec: MenuSpec) => void; action?: MenuAction }) {
  if (brief)
    return (
      <BriefCard item={item} brief={brief} at={at} now={now}>
        <Said item={item} brief now={0} who={brief.by === 'codealong' ? 'Codealong' : 'Another session'} onMenu={onMenu} action={action} />
      </BriefCard>
    );
  if (item.kind === 'codealong')
    return (
      <CodealongCard item={item} at={at} glance={item.glance ?? undefined} now={now} side={side}>
        <Said item={item} now={0} who="Codealong" onMenu={onMenu} />
      </CodealongCard>
    );
  return (
    <PeerCard item={item} at={at} now={now} sessionKey={sessionKey} side={side}>
      <Said item={item} now={0} who={peerLabel(item)} onMenu={onMenu} />
    </PeerCard>
  );
}

/** Why a held message can't be edited here: its words can't be had (`heldWords`), or the box below
 *  is a side conversation's, which they'd only reach once it's put away. */
export const uneditable = (words: string | null, aside: boolean) => (words == null ? 'Edit it where it was written: it has a paste or an image Codealong can’t bring back' : aside ? 'Edit once the side conversation is put away: the box below is its' : null);

/** A message of yours the session's record doesn't have yet, faint, saying where it is, and
 *  `action` after that. */
export function NotYetSaid({ prompt, body, state, action, className, children }: { prompt: string; body: ReactNode; state: string; action?: ReactNode; className?: string; children?: ReactNode }) {
  return (
    <div className={cx('ca-thread-said', 'is-you', 'is-ahead', className)} data-prompt={prompt}>
      <span className="ca-sr">You</span>
      {body}
      <div className="ca-thread-meta">
        <span className="ca-meta">{state}</span>
        {action}
      </div>
      {children}
    </div>
  );
}

/** Where a message of yours the record doesn't have yet is: what's said under it, and the class it
 *  goes by; its key among the prompts; and for one the session shows no sign of having taken, a way
 *  to look. */
interface SentState {
  says: string;
  className: string;
  prompt?: string;
  check?: ReactNode;
}

/** One held says how long by the window's `now`, as a listed one does: it's the only row of one whose
 *  harness says only that it holds something (Antigravity's command line sets `queuedAt` and no
 *  list). `onOpen` opens where it runs to look for it there: none for a session Codealong runs
 *  itself, whose conversation is this one. */
function sentState(a: Ahead, key: string, now: number, onOpen?: () => void): SentState {
  return {
    says: a.doneAt == null ? 'Sending…' : a.queued ? queuedState(harnessOfKey(key), a.at, now) : a.unconfirmed ? 'Not in the session yet' : 'Sent',
    className: cx('is-ahead', a.doneAt == null && 'is-going', a.unconfirmed && 'is-unconfirmed'),
    prompt: sentKey(a.id),
    check: a.unconfirmed && (
      <div className="ca-thread-askrow">
        <span>It went, but the session hasn’t shown it. It may not have reached it.</span>
        {onOpen && (
          <Button size="sm" icon="arrow-up-right" onClick={onOpen}>
            Open to check
          </Button>
        )}
        <Button variant="ghost" size="sm" icon="x" title="Stop showing this" aria-label="Stop showing this" onClick={() => dismiss(a.id)} />
      </div>
    ),
  };
}

/** A sent message's key among the rows and the prompts, which the prompt the record has for it keeps
 *  as its row's (ahead.ts `sentAs`): the row that said Sent is the one that says when, its pictures
 *  drawn already. */
export const sentKey = (id: string) => `ahead:${id}`;

/** Each prompt's key among the rows of the session's conversation: the one it had as you sent it,
 *  where it was read back as that (`found`, now or before), else its own. */
export function useSaidKey(session: string, found: readonly Found[]): (it: TranscriptItem) => string {
  const readAs = useMemo(() => new Map(found.map((f) => [f.as, f.id])), [found]);
  return (it) => {
    const own = keyOf(it);
    const id = readAs.get(own) ?? sentAs(session, own);
    return id === undefined ? own : sentKey(id);
  };
}

/** A message of yours on its way, one its harness holds until the turn ends, or one the session
 *  shows no sign of having taken, as the row it will be once the record has it: a prompt of yours,
 *  your answers to its questions, or another session's card where its harness held that one and you
 *  sent it into the turn (Send now). */
export function sentRow(a: Ahead, { now, sessionKey, onOpen, who = 'You' }: { now: number; sessionKey?: string; onOpen?: () => void; who?: string }): ReactNode {
  const c = a.change;
  if (c.kind !== 'send') return null;
  const key = sentKey(a.id);
  const sent = sentState(a, c.key, now, onOpen);
  const held = c.held ? heldItem(c.held) : null;
  if (held)
    return (
      <Fragment key={key}>
        <SentCard item={held} at={a.at} now={0} sessionKey={sessionKey} side={<span className="ca-meta">{sent.says}</span>} />
        {sent.check}
      </Fragment>
    );
  const given = c.given && c.given !== 'words' ? c.given : null;
  const item: TranscriptItem = { at: a.at, kind: given ? 'result' : 'you', text: c.text, failed: false, cursor: 0, n: 0, ...(given && { answers: givenLists(given.answers) }) };
  return <Said key={key} item={item} asked={given?.questions} now={0} who={who} head={a.at} sent={given ? { ...sent, prompt: undefined } : sent} />;
}

/** The conversation's rows with what a team said about it among them, each where its time falls
 *  (sessionComments.ts `placeNotes`), once the conversation is read: until then none is drawn,
 *  since it isn't known yet which go where and which wait for a page further back. What you've `sent`
 *  that the record doesn't have comes after them, in one list with them, so that a row goes on
 *  as the record's once that has it (`sentKey`). */
export function RowsAndNotes({ rows, notes, fromStart, loaded, render, sent }: { rows: ThreadRow[]; notes: readonly ThreadNote[]; fromStart: boolean; loaded: boolean; render: (r: ThreadRow) => ReactNode; sent: ReactNode[] }) {
  const placed = useMemo(() => placeNotes(rows, loaded ? notes : [], fromStart), [rows, notes, fromStart, loaded]);
  return <>{[...placed.map((p) => ('note' in p ? <Fragment key={`note:${p.note.id}`}>{p.note.node}</Fragment> : render(p.row))), ...sent]}</>;
}
