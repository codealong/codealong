// A bot's conversation (botConversation.ts), in its panel in place of its session's record: what
// you wrote, its replies and what it said by itself, what it said on the way through a turn of
// yours (its answers to what you sent into it, and its other updates folded into a line), the
// turns something else woke it for folded into a line, the files it put in front of you in any of
// them, as the card its session's record has (SentFiles.tsx), and where another of its sessions
// took over. Its session's record is a step away:
// the header's Session shows it, a turn's own button finds the turn's words there (ThreadFind.tsx),
// and the header's Conversation goes back. While its session works on what you wrote, its reply
// shows as it's written, its latest words staying till newer ones come; while it works on anything
// else, a line says so; and your messages queued
// for its turn show below with Send now, Edit and Remove (QueuedMessages.tsx).

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { claimedIn, delivered, sentAt } from '../ahead';
import { earlierWords, type Away } from '../away';
import { botConversation, onHostedStream, sessionPage, sessionStream, showMain } from '../api';
import { aboutLinks, answersYou, BOT_PAGE, botRows, handedSince, landingWords, placeBotSends, saidOn, toYouIn, type ToYou, showBotConversation, showBotSession, showBotSessionFind, useBotView, withEarlier, withTail, yoursOf, type BotRow, type BotShown } from '../botConversation';
import { sessionNamed } from '../codealongLinks';
import { below, showContextMenu } from '../contextMenu';
import { shortOf } from '../devices';
import { absolute, agoPhrase, count, duration } from '../format';
import { waitingOnHelpers } from '../lanes';
import { inBotConversation } from '../inRecord';
import { keepBot, keptBot } from '../keptThreads';
import { latestWords, LiveReply, wordsOf } from '../liveReply';
import { BOT_SAID, type BotEntry, type BotItem, type BotStatusLine, type Session, type TranscriptItem } from '../types';
import { AboutLinks } from './AboutLinks';
import { AwayLine, saidAt, useCutOff } from './AwayLine';
import { BotAskInline } from './BotAsk';
import { ImagesFrom } from './DescriptionEditor';
import { inline, Markdown } from './Markdown';
import { BotTeammates } from './BotTeammates';
import { BotWords } from './BotWords';
import { FilesHereContext } from './filePreview/filesHere';
import { PicturesOf } from './LocalImage';
import { linkHost } from './PrLink';
import { keysIn } from '../platform';
import { Button, cx, Icon } from './primitives';
import { QueuedMessagesList, useQueuedMessages } from './QueuedMessages';
import { SentFiles, ThreadGrows } from './SentFiles';
import { goToEnd, stillAt } from './slide';
import { Placed, Said, sentRow, Writing } from './ThreadRows';
import type { FindAsk } from './ThreadFind';
import { Waiting, Working, WorkingLine } from './Working';

/** Shows session `key` in the main window, finding `words` in its record where there are some: as
 *  a link to it would where the window lists it, and from the archive once it's been put away (a
 *  bot's earlier session, once another took over). `lane` is where to look for it when the window
 *  doesn't list it. The window comes forward on it, or stays as it was when it can't. */
export function revealSessionKey(key: string, lane: string | null | undefined, words: string | null = null): void {
  const placed = sessionNamed(linkHost.sessions(), key);
  void showMain({ kind: 'session', laneId: placed?.lane.id ?? lane ?? '', key, find: words ?? undefined });
}

export interface BotConversationProps {
  /** Why nothing reaches the device it's on (away.ts): what was read stays, or its last page this
   *  Mac kept (peers/kept.rs), with a line under it that says so. */
  away?: Away | null;
  bot: BotItem;
  /** Its session now, none while it has none. */
  session: Session | null;
  now: number;
  /** Shows its session's record, finding `words` there where there are some. */
  onShowSession?: (words: string | null) => void;
  /** True when the reply box below sends to this session, enabling Edit on queued messages. */
  answeredBelow?: boolean;
  /** Opens where a non-hosted session runs when an optimistic send goes unconfirmed. */
  onOpen?: () => void;
}

/** What's read of a bot's conversation, for the bot shown now, why the last read didn't work, unless
 *  its device was away, and the way to a page further back, `adding` being heard as that goes in. */
function useBotPages(bot: BotItem, isAway: boolean, awayNow: { readonly current: boolean }, adding: () => void) {
  const [read, setShown] = useState<BotShown | null>(null);
  // As this window last showed it (keptThreads.ts), until it's read now.
  const mine = read?.bot === bot.id ? read : keptBot(bot.id);
  useEffect(() => {
    if (read) keepBot(read);
  }, [read]);
  const [failed, setFailed] = useState<{ why: string; away: boolean } | null>(null);
  // Its last page, read again as it's added to (`said`, which the server watches), as its device
  // goes away, for the page this Mac kept, and as it comes back.
  useEffect(() => {
    let live = true;
    botConversation(bot.id, null, BOT_PAGE).then(
      (page) => {
        if (!live) return;
        setShown((was) => withTail(was?.bot === bot.id ? was : keptBot(bot.id), bot.id, page));
        setFailed(null);
      },
      (e: unknown) => live && setFailed({ why: String(e), away: awayNow.current }),
    );
    return () => {
      live = false;
    };
  }, [bot.id, bot.said, isAway, awayNow]);
  const readEarlier = () => {
    if (!mine) return;
    botConversation(bot.id, mine.start, BOT_PAGE).then(
      (page) => {
        adding();
        setShown((was) => {
          const from = was?.bot === bot.id ? was : keptBot(bot.id);
          return from ? withEarlier(from, page) : was;
        });
      },
      (e: unknown) => setFailed({ why: String(e), away: awayNow.current }),
    );
  };
  return { mine, failed, readEarlier };
}

export function BotConversation({ bot, session, away = null, now, onShowSession, answeredBelow = false, onOpen }: BotConversationProps) {
  const { isAway, awayNow, cut } = useCutOff(away);
  const scroller = useRef<HTMLDivElement>(null);
  // Whether the view is at its end, where what's added brings it along; and how tall it was before
  // a page further back went in ahead of it, which keeps what was in view where it was.
  const atEnd = useRef(true);
  const before = useRef<number | null>(null);
  // Where the view was last put at the end: while it hasn't moved from there it's at the end,
  // whatever has taken room below since and isn't heard of yet (SessionThread.tsx `endAt`).
  const endAt = useRef<number | null>(null);
  const toEnd = useCallback((el: HTMLElement, slides = false) => {
    goToEnd(el, slides, () => {});
    endAt.current = el.scrollTop;
    atEnd.current = true;
  }, []);
  const { mine, failed, readEarlier } = useBotPages(bot, isAway, awayNow, () => (before.current = scroller.current?.scrollHeight ?? null));
  const entries = mine?.entries ?? NONE;
  const queue = useQueuedMessages(session, { userOnly: true });
  const { visibleSends } = queue;
  const { showing: sent, found } = useMemo(() => inBotConversation(queue.sends, entries, claimedIn(session?.key ?? '')), [queue.sends, entries, session?.key]);
  const showing = useMemo(() => visibleSends(sent), [visibleSends, sent]);
  const yours = showing.length + queue.queued.length;
  useEffect(() => {
    for (const f of found) delivered(f.id, f.as);
  }, [found]);
  const follow = useCallback(
    (slides = false) => {
      const el = scroller.current;
      if (el && atEnd.current) toEnd(el, slides);
    },
    [toEnd],
  );
  // A picture takes its room once it comes, long after the view was placed: at the end it stays
  // there, and one above what's in view leaves that where it was, as in a session's conversation.
  const grew = useCallback(
    (what: Element, by: number) => {
      const el = scroller.current;
      if (!el) return;
      if (atEnd.current) toEnd(el);
      else if (what.getBoundingClientRect().top < el.getBoundingClientRect().top) el.scrollTop += by;
    },
    [toEnd],
  );
  const read = useRef(false);
  // The view gets shorter as what's under it grows (a picture coming in what it asks you, over the
  // box): one at the end stays there.
  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    let view = el.clientHeight;
    const watch = new ResizeObserver(() => {
      if (el.clientHeight === view) return;
      view = el.clientHeight;
      follow();
    });
    watch.observe(el);
    return () => watch.disconnect();
  }, [follow]);
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && before.current != null) el.scrollTop += el.scrollHeight - before.current;
    before.current = null;
    // What's added since it was read slides in (slide.ts).
    follow(read.current);
    read.current = entries.length > 0;
  }, [entries, queue.unheld, isAway, follow]);
  const shownSends = useRef(0);
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && yours > shownSends.current) toEnd(el, true);
    shownSends.current = yours;
  }, [yours, toEnd]);
  const rows = useMemo(() => botRows(entries), [entries]);
  const placed = useMemo(
    () => (session ? placeBotSends(rows, showing, { allSends: queue.sends, found, claimedAt: (step) => sentAt(session.key, step) }) : placeBotSends(rows, [])),
    [rows, showing, found, queue.sends, session],
  );
  const answering = !!session && answersYou(entries, session);
  const current = (e: BotEntry) => !!session && (e.session === session.key || (e.n != null && e.n === bot.n));
  // A turn of its session now shows in its record, found by its words; one of another session's
  // shows that session, found the same way, from the archive once it's been put away.
  const inSession = (e: BotEntry) => (current(e) ? onShowSession && (() => onShowSession(landingWords(e.text))) : e.session ? () => revealSessionKey(e.session!, bot.worktree, landingWords(e.text)) : undefined);
  return (
    // What's named in it is on its Mac, as in a session's conversation (SessionThread.tsx), or for
    // what it said before it moved here or there, on the one it was on.
    <ImagesFrom.Provider value={shortOf(bot.id)}>
      <ThreadGrows.Provider value={grew}>
      <div
        ref={scroller}
        className={cx('ca-thread', 'ca-botconv', cut && 'is-away')}
        role="log"
        aria-label={`Your conversation with ${bot.name}`}
        onScroll={(e) => {
          const el = e.currentTarget;
          endAt.current = stillAt(el, endAt.current);
          atEnd.current = endAt.current != null || el.scrollHeight - el.scrollTop - el.clientHeight < 24;
        }}
      >
        {!!mine && mine.start > 0 && <Earlier away={away} onRead={readEarlier} />}
        {failed && <Unread failed={failed} away={away} session={session} shown={!!mine} now={now} />}
        {!!mine && entries.length === 0 && yours === 0 && <p className="ca-empty">Nothing said yet. What you write below goes to {bot.name}, and its replies show here; what else wakes it shows only when it has something to tell you.</p>}
        {placed.map((p) =>
          p.kind === 'sent' ? (
            sentRow(p.send, { now, sessionKey: session!.key, onOpen: session!.hosted ? undefined : onOpen })
          ) : (
            <ImagesFrom.Provider key={rowKey(p.row)} value={saidOn(bot, ('entries' in p.row ? p.row.entries[0] : p.row.entry).session)}>
              <Row row={p.row} bot={bot} now={now} away={isAway} inSession={inSession} />
            </ImagesFrom.Provider>
          ),
        )}
        {mine && <AwayLine away={away} shown="page" working={session?.status === 'working'} now={now} />}
        {session && !away && <AtNow bot={bot} session={session} entries={entries} answering={answering} now={now} onGrow={follow} />}
        {session && <QueuedMessagesList session={session} queue={queue} now={now} answeredBelow={answeredBelow} away={away} />}
      </div>
      </ThreadGrows.Provider>
    </ImagesFrom.Provider>
  );
}

/** The way to the page before what shows, or that it's on its device, which can't be asked now. */
function Earlier({ away, onRead }: { away: Away | null; onRead: () => void }) {
  if (away) return <div className="ca-thread-start">{earlierWords(away)}</div>;
  return (
    <button type="button" className="ca-linkbtn ca-botconv-earlier" onClick={onRead}>
      Earlier in the conversation
    </button>
  );
}

/** The conversation couldn't be read: why, or while its device is away, and as it's read once that's
 *  back, the last words of its `session`, which the board has. What was read already (`shown`)
 *  stays instead, as it was. */
function Unread({ failed, away, session, shown, now }: { failed: { why: string; away: boolean }; away: Away | null; session: Session | null; shown: boolean; now: number }) {
  if (!away && !failed.away)
    return (
      <p className="ca-botconv-failed" role="alert">
        Codealong couldn’t read the conversation: {failed.why}
      </p>
    );
  if (shown) return null;
  const words = session?.excerpt;
  return (
    <>
      {session && words && <BotSaid entry={{ kind: 'reply', at: saidAt(session), text: words }} now={now} />}
      <AwayLine away={away} shown={words ? 'words' : 'nothing'} now={now} />
    </>
  );
}

/** What its session does now: its reply to you as it's written, at work on something else, or
 *  waiting on its helpers. */
function AtNow({ bot, session, entries, answering, now, onGrow }: { bot: BotItem; session: Session; entries: BotEntry[]; answering: boolean; now: number; onGrow: () => void }) {
  if (session.status !== 'working') return waitingOnHelpers(session) ? <Waiting session={session} onGrow={onGrow} /> : null;
  return answering ? <Answering bot={bot} session={session} entries={entries} now={now} onGrow={onGrow} /> : <AtWork session={session} />;
}

const NONE: BotEntry[] = [];
const NO_ITEMS: TranscriptItem[] = [];

const rowKey = (r: BotRow) => {
  if (r.kind === 'files') return `files${r.handed.at}${r.handed.sent.files[0]}`;
  return r.kind === 'quiet' || r.kind === 'updates' ? `${r.kind[0]}${r.entries[0].at}` : `${r.kind}${r.entry.at}${r.entry.kind}`;
};

function Row({ row, bot, now, away, inSession }: { row: BotRow; bot: BotItem; now: number; away: boolean; inSession: (e: BotEntry) => (() => void) | undefined }) {
  if (row.kind === 'you') {
    if (row.entry.answers && Object.keys(row.entry.answers).length > 0) {
      const answered: TranscriptItem = { at: row.entry.at, kind: 'result', text: '', answers: row.entry.answers, failed: false, cursor: 0, n: 0 };
      return <Said item={answered} asked={row.asked} now={now} who="You" foot={row.entry.at} />;
    }
    const { item, result } = yoursOf(row.entry);
    return <Said item={item} result={result} now={now} who="You" foot={row.entry.at} />;
  }
  if (row.kind === 'took-over') return <TookOver entry={row.entry} now={now} />;
  if (row.kind === 'quiet') return <Quiet bot={bot} entries={row.entries} now={now} inSession={inSession} />;
  if (row.kind === 'updates') return <Updates bot={bot} entries={row.entries} now={now} inSession={inSession} />;
  if (row.kind === 'files') return <Files row={row} bot={bot} now={now} onShow={inSession(row.entry)} />;
  return (
    <BotWords bot={bot} session={row.entry.session} at={row.entry.at}>
      {row.kind === 'ask' ? <BotAskInline bot={bot} row={row} now={now} away={away} /> : <BotSaid entry={row.entry} now={now} onShow={row.entry.kind === 'post' ? undefined : inSession(row.entry)} />}
    </BotWords>
  );
}

/** A reply, a post, or a turn that failed, as a session's reply shows in its record: its words,
 *  what it's about, and under them when, how long its turn took, what woke a turn that failed, and
 *  the way to its turn in the session. Who said it goes without saying: everything at the left is
 *  the bot's, as everything at the right is yours. */
function BotSaid({ entry: e, now, onShow }: { entry: BotEntry; now: number; onShow?: () => void }) {
  const about = aboutLinks(e.about);
  const took = e.from != null && e.kind !== 'post' ? Math.max(0, e.at - e.from) : null;
  return (
    <div className={cx('ca-botconv-said', e.failed && 'is-failed')}>
      {e.failed && <p className="ca-botconv-error">{e.kind === 'turn' ? 'This turn ended in an error.' : 'Its turn ended in an error before it was done.'}</p>}
      {e.text && <Markdown text={e.text} className="ca-thread-agent" />}
      {about.length > 0 && <AboutLinks links={about} />}
      <BotTeammates about={e.about} />
      <div className="ca-botconv-foot">
        <span title={absolute(e.at)}>{agoPhrase(e.at, now)}</span>
        {took != null && <span>Worked {duration(e.at - took, e.at)}</span>}
        {e.kind === 'turn' && e.cause && <span className="ca-botconv-cause">{e.cause}</span>}
        {onShow && <ShowTurn onShow={onShow} />}
      </div>
    </div>
  );
}

/** Files it put in front of you, asked for by the entry that has them (`BOT_SAID`). Its words under
 *  them say when; where those are folded away, the card does, with what woke it and the way to its
 *  turn. What it put there on another machine than it's on now is that machine's, so a bot that
 *  moved since has them only named, unless they're here. */
function Files({ row, bot, now, onShow }: { row: Extract<BotRow, { kind: 'files' }>; bot: BotItem; now: number; onShow?: () => void }) {
  const { entry: e, handed, alone } = row;
  const card = <SentFiles sent={handed.sent} cursor={e.at} n={BOT_SAID} at={handed.at} />;
  return (
    <div className="ca-botconv-said">
      {saidOn(bot, e.session) === shortOf(bot.id) ? card : <FilesHereContext.Provider value={null}>{card}</FilesHereContext.Provider>}
      {alone && (
        <div className="ca-botconv-foot">
          <span title={absolute(handed.at)}>{agoPhrase(handed.at, now)}</span>
          {e.cause && <span className="ca-botconv-cause">{e.cause}</span>}
          {onShow && <ShowTurn onShow={onShow} />}
        </div>
      )}
    </div>
  );
}

/** Turns that said nothing to you, as one line, open to a line each. */
function Quiet({ bot, entries, now, inSession }: { bot: BotItem; entries: BotEntry[]; now: number; inSession: (e: BotEntry) => (() => void) | undefined }) {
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
                  {e.text && (
                    <BotWords bot={bot} session={e.session} at={e.at}>
                      {inline(e.text)}
                    </BotWords>
                  )}
                </span>
                {show && <ShowTurn onShow={show} />}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

/** What it said on the way through a turn of yours, as one line with the latest of it, open to
 *  each in full. */
function Updates({ bot, entries, now, inSession }: { bot: BotItem; entries: BotEntry[]; now: number; inSession: (e: BotEntry) => (() => void) | undefined }) {
  const [open, setOpen] = useState(false);
  const last = entries[entries.length - 1];
  return (
    <div className={cx('ca-botconv-quiet', open && 'is-open')}>
      <button type="button" className="ca-botconv-quiet-head" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Icon name={open ? 'chevron-down' : 'chevron-right'} size={12} />
        <span className="ca-botconv-quiet-count">{count(entries.length, 'update')}</span>
        {!open && <span className="ca-botconv-quiet-what">{inline(firstLine(last.text ?? ''))}</span>}
        <span className="ca-meta" title={absolute(last.at)}>
          {agoPhrase(last.at, now)}
        </span>
      </button>
      {open && (
        <div className="ca-botconv-updates">
          {entries.map((e) => (
            <BotWords key={`${e.at}${e.session ?? ''}`} bot={bot} session={e.session} at={e.at}>
              <BotSaid entry={e} now={now} onShow={inSession(e)} />
            </BotWords>
          ))}
        </div>
      )}
    </div>
  );
}

/** The first line of what it said, for a line that stands for it. */
const firstLine = (text: string) => text.trim().split('\n')[0];

/** The way to a turn in its session's record, which finds the turn's words there: shown on the
 *  turn under the pointer, as the header's Session shows the whole record. */
function ShowTurn({ onShow }: { onShow: () => void }) {
  return <Button variant="ghost" size="sm" icon="file-text" className="ca-botconv-show" aria-label="Show it in the session" title="Show this turn in its session, with every call it made" onClick={onShow} />;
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

/** Its reply to what you wrote, as it's written: the working line, the files it's put in front of
 *  you and its latest words since the last prompt from its record, whatever it's done since (which
 *  the conversation has only once it's moved on from them: voice.rs `read_turns`), and what it's
 *  writing ahead of that. */
function Answering({ bot, session: s, entries, now, onGrow }: { bot: BotItem; session: Session; entries: BotEntry[]; now: number; onGrow: () => void }) {
  const [reply] = useState(() => new LiveReply());
  const [items, setItems] = useState<TranscriptItem[]>(NO_ITEMS);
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
  // What its record has of the reply so far.
  useEffect(() => {
    let live = true;
    sessionPage(s.key, null).then(
      (p) => live && setItems(p.items),
      // What it writes ahead of its record still shows.
      () => {},
    );
    return () => {
      live = false;
    };
  }, [s.key, s.lastActivity]);
  const recorded = useMemo(() => latestWords(items), [items]);
  const handed = useMemo(() => handedSince(items, entries), [items, entries]);
  useLayoutEffect(onGrow, [recorded, handed, onGrow]);
  const words = useMemo(() => (recorded ? [wordsOf(recorded.text)] : []), [recorded]);
  return (
    <div className="ca-botconv-said is-writing">
      <Working session={s} tips={false} reply={reply} onGrow={onGrow} />
      {/* Still only in its session's record, so what it names is asked for from there. */}
      {handed.map((it) => (
        <SentFiles key={`${it.cursor}:${it.n}`} sent={it.sent!} cursor={it.cursor} n={it.n} at={it.at} />
      ))}
      {recorded && (
        <PicturesOf session={s.key}>
          <Placed cursor={recorded.cursor} n={recorded.n}>
            <Markdown text={recorded.text} className="ca-thread-agent" />
          </Placed>
        </PicturesOf>
      )}
      <Writing reply={reply} active recorded={words} now={now} who={bot.name} onShown={onGrow} />
    </div>
  );
}

/** Its session at work on something you didn't write. */
function AtWork({ session: s }: { session: Session }) {
  return (
    <div className="ca-botconv-atwork">
      <WorkingLine since={s.lastPromptAt ?? null} word="At work" />
    </div>
  );
}

/** To the right of a bot's session's open button in its header: shows its session's record in the
 *  panel, pressed while it does, and a click there goes back to its conversation, as Esc and ⌃- do. */
export function BotViewButton({ bot, record, onClick }: { bot: BotItem; record: boolean; onClick: () => void }) {
  return (
    <Button
      variant="ghost"
      size="sm"
      icon="file-text"
      aria-label="Show the session"
      aria-pressed={record}
      className={cx('ca-botconv-view', record && 'is-on')}
      title={record ? keysIn(`Back to your conversation with ${bot.name} (Esc, ⌃-)`) : `Show its session: every call and reply, where the conversation has what ${bot.name} said to you`}
      onClick={onClick}
    />
  );
}

/** Over a bot's session's record in its panel: which session this is, and its earlier ones, each
 *  shown as a link to it would. */
export function BotSessionBar({ bot, now }: { bot: BotItem; now: number }) {
  return (
    <div className="ca-botconv-bar">
      <span className="ca-botconv-bar-which">
        Session {bot.n}
        {bot.since ? ` · began ${agoPhrase(bot.since, now)}` : ''}
      </span>
      {bot.past.length > 0 && (
        <Button
          size="sm"
          variant="ghost"
          icon="history"
          aria-haspopup="menu"
          onClick={(e) => void showContextMenu(bot.past.slice(0, 12).map((p) => ({ label: `Session ${p.n} · ended ${agoPhrase(p.to, now)}`, run: () => revealSessionKey(p.key, bot.worktree) })), below(e.currentTarget))}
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
    <span className="ca-botconv-status" title={`${status.line}\nIts status, as it set it ${agoPhrase(status.at, now)}`}>
      {status.line}
    </span>
  );
}

/** What a bot's session's panel shows of its bot (`bot`, for its session now in the main window's
 *  panel; none otherwise): its conversation in place of the session's record, or, once the record
 *  is asked for, the bar over it and the words to find in it; and the header's button between the
 *  two (`button`). A search's hit in the record (`find`: the main window's search, the quick
 *  panel's) asks for it, on its words. While the panel shows its terminal (`terminal`), which
 *  stands in for both, there's neither, nor the button. */
export function useBotPanel(s: Session, bot: BotItem | undefined, now: number, find: FindAsk | null | undefined, terminal = false, answeredBelow = false, onOpen?: () => void, away: Away | null = null): { shown: ReactNode; record: boolean; find: FindAsk | null; button?: ReactNode; toYou?: ToYou } {
  const view = useBotView(s.key);
  const toYou = useToYou(bot && !terminal && view.session ? bot : null, s.key);
  const has = !!bot;
  const [words, n] = [find?.words, find?.n];
  useEffect(() => {
    if (has && words != null && n != null) showBotSessionFind(s.key, { words, n });
  }, [has, s.key, words, n]);
  if (!bot) return { shown: null, record: true, find: find ?? null };
  if (terminal) return { shown: null, record: false, find: null };
  if (!view.session) return { shown: <BotConversation away={away} bot={bot} session={s} now={now} onShowSession={(w) => showBotSession(s.key, w)} answeredBelow={answeredBelow} onOpen={onOpen} />, record: false, find: null, button: <BotViewButton bot={bot} record={false} onClick={() => showBotSession(s.key, null)} /> };
  return { shown: <BotSessionBar bot={bot} now={now} />, record: true, find: view.find, button: <BotViewButton bot={bot} record onClick={() => showBotConversation(s.key)} />, toYou };
}

/** What of session `key`'s record its bot's conversation has as its replies (`toYouIn`), from the
 *  conversation's last page, read again as it's added to; none while `bot` is none. */
function useToYou(bot: BotItem | null, key: string): ToYou | undefined {
  const [toYou, setToYou] = useState<ToYou | undefined>(undefined);
  const id = bot?.id;
  const said = bot?.said;
  const n = bot?.n ?? 0;
  useEffect(() => {
    if (!id) return setToYou(undefined);
    let live = true;
    botConversation(id, null, BOT_PAGE).then(
      (page) => live && setToYou(toYouIn(page.entries, key, n)),
      // The record shows as it is, unmarked.
      () => live && setToYou(undefined),
    );
    return () => {
      live = false;
    };
  }, [id, said, key, n]);
  return toYou;
}
