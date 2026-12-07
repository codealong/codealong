// A bot's conversation (botConversation.ts), in its panel in place of its session's record: what
// you wrote, its replies and what it said by itself, the turns something else woke it for folded
// into a line, and where another of its sessions took over. Its session's record is a step away:
// In the session on a turn finds the turn's words there (ThreadFind.tsx), and the bar over the
// record goes back. While its session works on what you wrote, its reply shows as it's written;
// while it works on anything else, a line says so, with a way to watch it in the session.

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { botConversation, onHostedStream, sessionPage, sessionStream } from '../api';
import { aboutText, BOT_PAGE, botRows, landingWords, showBotConversation, showBotSession, unanswered, useBotView, type BotRow } from '../botConversation';
import { sessionNamed } from '../codealongLinks';
import { below, showContextMenu } from '../contextMenu';
import { absolute, agoPhrase, count, duration } from '../format';
import { LiveReply } from '../liveReply';
import type { BotEntry, BotItem, BotStatusLine, Session, TranscriptItem } from '../types';
import { Markdown } from './Markdown';
import { linkHost } from './PrLink';
import { Button, cx, Icon, SessionEmblem } from './primitives';
import { Said, Writing } from './ThreadRows';
import type { FindAsk } from './ThreadFind';
import { Working, WorkingLine } from './Working';

/** Shows the session `key` as a link to it would, where the window lists it: true if it did. */
export function showSessionNamed(key: string): boolean {
  const placed = sessionNamed(linkHost.sessions(), key);
  const actions = linkHost.actions();
  if (!placed || !actions) return false;
  actions.showSession(placed.lane, placed.session);
  return true;
}

export interface BotConversationProps {
  bot: BotItem;
  /** Its session now, none while it has none. */
  session: Session | null;
  now: number;
  /** Shows its session's record, finding `words` there where there are some. */
  onShowSession?: (words: string | null) => void;
}

export function BotConversation({ bot, session, now, onShowSession }: BotConversationProps) {
  const [entries, setEntries] = useState<BotEntry[]>([]);
  const [start, setStart] = useState(0);
  const [pages, setPages] = useState(1);
  const [failed, setFailed] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);
  const scroller = useRef<HTMLDivElement>(null);
  // Whether the view is at its end, where what's added brings it along.
  const atEnd = useRef(true);
  // Read again as it's added to (`said`, which the server watches) and as more is asked for.
  useEffect(() => {
    let live = true;
    botConversation(bot.id, null, BOT_PAGE * pages).then(
      (c) => {
        if (!live) return;
        setEntries(c.entries);
        setStart(c.start);
        setFailed(null);
        setLoaded(true);
      },
      (e: unknown) => live && setFailed(String(e)),
    );
    return () => {
      live = false;
    };
  }, [bot.id, bot.said, pages]);
  const follow = useCallback(() => {
    const el = scroller.current;
    if (el && atEnd.current) el.scrollTop = el.scrollHeight;
  }, []);
  useLayoutEffect(follow, [entries, follow]);
  const rows = botRows(entries);
  const waiting = unanswered(entries);
  const working = session?.status === 'working';
  const current = (e: BotEntry) => !!session && (e.session === session.key || (e.n != null && e.n === bot.n));
  // A turn of its session now shows in its record, found by its words; one of another session's
  // shows that session, as its link would.
  const inSession = (e: BotEntry) => (current(e) ? onShowSession && (() => onShowSession(landingWords(e.text))) : e.session ? () => void showSessionNamed(e.session!) : undefined);
  return (
    <div
      ref={scroller}
      className="ca-thread ca-botconv"
      role="log"
      aria-label={`Your conversation with ${bot.name}`}
      onScroll={(e) => {
        const el = e.currentTarget;
        atEnd.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
      }}
    >
      {start > 0 && (
        <button type="button" className="ca-linkbtn ca-botconv-earlier" onClick={() => setPages(pages + 1)}>
          Earlier in the conversation
        </button>
      )}
      {failed && (
        <p className="ca-botconv-failed" role="alert">
          Codealong couldn’t read the conversation: {failed}
        </p>
      )}
      {loaded && entries.length === 0 && <p className="ca-empty">Nothing said yet. What you write below goes to {bot.name}, and its replies show here; what else wakes it shows only when it has something to tell you.</p>}
      {rows.map((r) => (
        <Row key={rowKey(r)} row={r} bot={bot} now={now} inSession={inSession} />
      ))}
      {working && session && (waiting.length > 0 ? <Answering bot={bot} session={session} now={now} onGrow={follow} /> : <AtWork session={session} onWatch={onShowSession && (() => onShowSession(null))} />)}
    </div>
  );
}

const rowKey = (r: BotRow) => (r.kind === 'quiet' ? `q${r.entries[0].at}` : `${r.kind}${r.entry.at}${r.entry.kind}`);

function Row({ row, bot, now, inSession }: { row: BotRow; bot: BotItem; now: number; inSession: (e: BotEntry) => (() => void) | undefined }) {
  if (row.kind === 'you') return <Said item={said(row.entry, 'you')} now={now} who="You" foot={row.entry.at} />;
  if (row.kind === 'took-over') return <TookOver entry={row.entry} now={now} />;
  if (row.kind === 'quiet') return <Quiet entries={row.entries} now={now} inSession={inSession} />;
  return <BotSaid entry={row.entry} bot={bot} now={now} onShow={row.entry.kind === 'post' ? undefined : inSession(row.entry)} />;
}

/** An entry as a conversation's row draws it. */
function said(e: BotEntry, kind: 'you' | 'agent'): TranscriptItem {
  return { at: e.at, kind, text: e.text ?? '', failed: !!e.failed, cursor: 0, n: 0 };
}

/** Who said it and when, over what the bot said. */
function Who({ bot, at, now, children }: { bot: BotItem; at: number; now: number; children?: React.ReactNode }) {
  return (
    <div className="ca-botconv-who">
      <SessionEmblem emblem={bot.face} of={bot.id} size={14} />
      <b>{bot.name}</b>
      <span className="ca-meta" title={absolute(at)}>
        {agoPhrase(at, now)}
      </span>
      {children}
    </div>
  );
}

/** A reply, a post, or a turn that failed: what it says to you, what it's about, and the way to
 *  its turn in the session. */
function BotSaid({ entry: e, bot, now, onShow }: { entry: BotEntry; bot: BotItem; now: number; onShow?: () => void }) {
  const about = aboutText(e.about);
  const took = e.from != null && e.kind !== 'post' ? Math.max(0, e.at - e.from) : null;
  return (
    <div className={cx('ca-botconv-said', e.failed && 'is-failed')}>
      <Who bot={bot} at={e.at} now={now}>
        {e.kind === 'turn' && e.cause && <span className="ca-botconv-cause">{e.cause}</span>}
      </Who>
      {e.failed && <p className="ca-botconv-error">{e.kind === 'turn' ? 'This turn ended in an error.' : 'Its turn ended in an error before it was done.'}</p>}
      {e.text && <Markdown text={e.text} className="ca-thread-agent" />}
      {about && <Markdown text={about} className="ca-botconv-about" />}
      {(onShow || took != null) && (
        <div className="ca-botconv-foot">
          {took != null && <span>Worked {duration(e.at - took, e.at)}</span>}
          {onShow && (
            <button type="button" className="ca-linkbtn" onClick={onShow}>
              In the session ›
            </button>
          )}
        </div>
      )}
    </div>
  );
}

/** Turns that said nothing to you, as one line, open to a line each. */
function Quiet({ entries, now, inSession }: { entries: BotEntry[]; now: number; inSession: (e: BotEntry) => (() => void) | undefined }) {
  const [open, setOpen] = useState(false);
  const last = entries[entries.length - 1];
  const first = entries[0].cause || 'Something else';
  return (
    <div className={cx('ca-botconv-quiet', open && 'is-open')}>
      <button type="button" className="ca-botconv-quiet-head" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Icon name={open ? 'chevron-down' : 'chevron-right'} size={12} />
        <span className="ca-botconv-quiet-count">{count(entries.length, 'quiet turn')}</span>
        <span className="ca-botconv-quiet-what">{entries.length > 1 ? `${first} and ${entries.length - 1} more` : first}</span>
        <span className="ca-meta" title={absolute(last.at)}>
          {agoPhrase(last.at, now)}
        </span>
      </button>
      {open && (
        <ul className="ca-botconv-quiet-list">
          {entries.map((e) => {
            const show = inSession(e);
            return (
              <li key={`${e.at}${e.session ?? ''}`}>
                <span className="ca-meta" title={absolute(e.at)}>
                  {agoPhrase(e.at, now)}
                </span>
                <span className="ca-botconv-quiet-note">
                  {e.cause && <b>{e.cause}</b>}
                  {e.cause && e.text ? ': ' : ''}
                  {e.text}
                </span>
                {show && (
                  <button type="button" className="ca-linkbtn" onClick={show}>
                    In the session ›
                  </button>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

function TookOver({ entry: e, now }: { entry: BotEntry; now: number }) {
  return (
    <div className="ca-botconv-took" role="separator">
      <span title={absolute(e.at)}>
        {e.text || `Session ${e.n ?? ''} took over`} · {agoPhrase(e.at, now)}
      </span>
    </div>
  );
}

/** Its reply to what you wrote, as it's written: the working line, and its words since its last
 *  call, from its record and from what it's writing ahead of that. */
function Answering({ bot, session: s, now, onGrow }: { bot: BotItem; session: Session; now: number; onGrow: () => void }) {
  const [reply] = useState(() => new LiveReply());
  const [recorded, setRecorded] = useState<string | null>(null);
  useEffect(() => {
    reply.clear();
    let live = true;
    sessionStream(s.key)
      .then((st) => live && reply.put(st, false))
      // Only what's ahead of its record, which the record shows once it's written.
      .catch(() => {});
    const off = onHostedStream((st) => {
      if (st.key === s.key) reply.put(st, true);
    });
    return () => {
      live = false;
      off();
    };
  }, [s.key, reply]);
  // What its record has written of the reply so far: its last words, if nothing came after them.
  useEffect(() => {
    let live = true;
    sessionPage(s.key, null).then(
      (p) => live && setRecorded(lastWords(p.items)),
      // What it writes ahead of its record still shows.
      () => {},
    );
    return () => {
      live = false;
    };
  }, [s.key, s.lastActivity]);
  useLayoutEffect(onGrow, [recorded, onGrow]);
  return (
    <div className="ca-botconv-said is-writing">
      <Who bot={bot} at={now} now={now} />
      <Working session={s} tips={false} reply={reply} onGrow={onGrow} />
      {recorded && <Markdown text={recorded} className="ca-thread-agent" />}
      <Writing reply={reply} active recorded={recorded} now={now} who={bot.name} onShown={onGrow} />
    </div>
  );
}

/** The agent's words at the end of a turn's record, when nothing (a call, a prompt) came after. */
function lastWords(items: readonly TranscriptItem[]): string | null {
  const last = items[items.length - 1];
  return last?.kind === 'agent' && last.text.trim() ? last.text : null;
}

/** Its session at work on something you didn't write, with the way to watch it there. */
function AtWork({ session: s, onWatch }: { session: Session; onWatch?: () => void }) {
  return (
    <div className="ca-botconv-atwork">
      <WorkingLine since={s.lastPromptAt ?? null} word="At work" />
      {onWatch && (
        <button type="button" className="ca-linkbtn" onClick={onWatch}>
          Watch it in the session ›
        </button>
      )}
    </div>
  );
}

/** Over a bot's session's record in its panel: the way back to its conversation, which session
 *  this is, and its earlier ones, each shown as a link to it would. */
export function BotSessionBar({ bot, now, onBack }: { bot: BotItem; now: number; onBack: () => void }) {
  const earlier = bot.past.filter((p) => linkHost.sessions().has(p.key));
  return (
    <div className="ca-botconv-bar">
      <Button size="sm" icon="chevron-left" onClick={onBack} title={`Back to your conversation with ${bot.name}`}>
        Back to the conversation
      </Button>
      <span className="ca-botconv-bar-which">
        Session {bot.n}
        {bot.since ? ` · began ${agoPhrase(bot.since, now)}` : ''}
      </span>
      {earlier.length > 0 && (
        <Button
          size="sm"
          variant="ghost"
          icon="history"
          aria-haspopup="menu"
          onClick={(e) => void showContextMenu(earlier.map((p) => ({ label: `Session ${p.n} · ended ${agoPhrase(p.to, now)}`, run: () => void showSessionNamed(p.key) })), below(e.currentTarget))}
        >
          Earlier sessions
        </Button>
      )}
    </div>
  );
}

/** A bot's one-line status, as its session last set it (`codealong bot status`), under its name. */
export function BotStatus({ status, now }: { status: BotStatusLine; now: number }) {
  return (
    <p className="ca-botconv-status" title={`Its status, as it set it ${agoPhrase(status.at, now)}`}>
      {status.line}
    </p>
  );
}

/** What a bot's session's panel shows of its bot (`bot`, for its session now in the main window's
 *  panel; none otherwise): its conversation in place of the session's record, or, once the record
 *  is asked for, the bar over it and the words to find in it. */
export function useBotPanel(s: Session, bot: BotItem | undefined, now: number): { shown: ReactNode; record: boolean; find: FindAsk | null } {
  const view = useBotView(s.key);
  if (!bot) return { shown: null, record: true, find: null };
  if (!view.session) return { shown: <BotConversation bot={bot} session={s} now={now} onShowSession={(words) => showBotSession(s.key, words)} />, record: false, find: null };
  return { shown: <BotSessionBar bot={bot} now={now} onBack={() => showBotConversation(s.key)} />, record: true, find: view.find };
}
