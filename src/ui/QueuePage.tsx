// The main window's Queue page (`[experimental] queue`): everything that waits on you as one list,
// beside the one you're on. What waits is Sessions', PRs' and Todo's apart; here it's in the order
// every window works through it (`[queue]`), each row saying what it wants of you, on one line or two
// (Rows, in View), and a reply another session suggested a click away. The one shown is a card, as in
// the waiting window, and goes on to the next as it's dealt with (WaitingWork.tsx, whose list this
// is). Its head says that order and opens Settings › Queue, where it's changed (`QueueSettings`). Talk
// goes through it out loud (queueTalk.ts), the page and the talk on one row. With nothing waiting it
// lists the sessions at work. What's listed and counted is queueView.ts's.

import { useEffect, type KeyboardEvent, type ReactNode } from 'react';
import { openCall, type Reveal } from '../api';
import { ago } from '../format';
import { sessionWhy } from '../lanes';
import { useVoice } from '../listening';
import type { View } from '../mainViews';
import { bare, platform } from '../platform';
import { queueWith, useFollowTalk, useQueueTalk } from '../queueTalk';
import { waitOrder } from '../queue';
import { errorText } from '../report';
import { dueWants, queueFoot, queueListed, queueSections, quickReply } from '../queueView';
import { reviewSince, statusTime, type WindowRow } from '../quick';
import type { Board, DevicesView, Lane } from '../types';
import { CallActs } from './CallActs';
import { DeviceBadge } from './DeviceBadge';
import { ListBar, ListTitle, ListTools, rowsOptions, rowsSetting, ViewMenu, type RowLines } from './ListBar';
import { Button, cx, Icon, Row, SectionHeader, SessionEmblem, SessionGlyph } from './primitives';
import { PrGlyph } from './PrsView';
import { ProjectPrefix, ProjectTag } from './ProjectSaid';
import { prWhy } from './QuickRows';
import { AheadChips } from './RaisedChips';
import { Resizer } from './Resizer';
import { Place, ProjectTile } from './RowEnd';
import { Reading } from './Tip';
import { TodoGlyph } from './TodoBits';
import { WaitingWork, type WaitingList } from './WaitingWork';

/** How much each row says: two lines, or one, as the other lists have it. */
const QUEUE_ROWS = rowsOptions('each with where it is, and under it what it wants of you', 'each with what it wants of you while there’s room, and its project at the end');

interface QueuePageProps {
  engineBoard: Board | null;
  board: Board | null;
  devices: DevicesView | null;
  deviceLanes: Lane[];
  /** The project shown, or all of them. */
  project: string;
  loading: boolean;
  lines: RowLines;
  onLines: (lines: RowLines) => void;
  /** Shows something in the view it belongs to. */
  reveal: (r: Reveal) => void;
  setView: (view: View) => void;
  /** Opens Settings › Queue. */
  onSettings: () => void;
  onResize: (width: number | null) => void;
}

export function QueuePage({ engineBoard, board, devices, deviceLanes, project, loading, lines, onLines, reveal, setView, onSettings, onResize }: QueuePageProps) {
  return (
    <WaitingWork
      // Another project's is another queue, gone through from its first.
      key={project}
      engineBoard={engineBoard}
      board={board}
      devices={devices}
      deviceLanes={deviceLanes}
      project={project}
      up
      read={!loading}
      lookedKey={null}
      ownWindow={false}
      showMain={reveal}
      list={(q) => (
        <>
          <QueueList q={q} project={project} loading={loading} lines={lines} onLines={onLines} setView={setView} onSettings={onSettings} />
          {/* Until the board is read there's no card either: the list takes its room, saying so. */}
          {!loading && <Resizer panel="after" cssVar="--panel-w" onResize={onResize} />}
        </>
      )}
    />
  );
}

const domIdOf = (key: string) => `ca-queue-${key}`;

/** The queue's settings, from the page they're about: which end of it goes first, and a click to
 *  Settings › Queue, the one place that changes that and what's in it. The gear alone while
 *  the board is read: the one the engine starts with has the default order, not yours. */
function QueueSettings({ queue, onOpen }: { queue: Board['queue'] | null; onOpen: () => void }) {
  const order = queue && waitOrder(queue.newest_first).label;
  return (
    <Button variant="ghost" size="sm" icon="settings" className="ca-queue-settings" aria-label={order ? `Queue settings: ${order}` : 'Queue settings'} title="What’s in your queue and in what order, here, in the notch and everywhere else it shows: opens Settings › Queue" onClick={onOpen}>
      {order}
    </Button>
  );
}

interface QueueListProps extends Pick<QueuePageProps, 'project' | 'loading' | 'lines' | 'onLines' | 'setView' | 'onSettings'> {
  q: WaitingList;
}

function QueueList({ q, project, loading, lines, onLines, setView, onSettings }: QueueListProps) {
  const { board, shown } = q;
  const { waiting, rows } = board ? queueListed(board, project) : { waiting: 0, rows: [] };
  const voice = useVoice();
  const talk = useQueueTalk();
  // The talk and the page are on one row, whichever moved.
  useFollowTalk(
    talk,
    rows.map((r) => r.key),
    shown,
    (key) => q.show(key, true),
  );
  // However it came to be shown: from the list, or from the card, going on to the next. The rows
  // changing height keep it in sight too.
  useEffect(() => {
    if (shown) document.getElementById(domIdOf(shown))?.scrollIntoView({ block: 'nearest' });
  }, [shown, lines]);
  /** ↑ ↓ on the list show the one before or after, the keyboard staying on it, and ⏎ goes to its
   *  box. */
  const keys = (e: KeyboardEvent) => {
    if (!bare(e)) return;
    const step = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0;
    if (step) {
      const at = rows.findIndex((r) => r.key === shown);
      const to = rows[at < 0 ? 0 : at + step];
      if (to) q.show(to.key, true);
    } else if (e.key === 'Enter') q.focusBox();
    else return;
    e.preventDefault();
    e.stopPropagation();
  };
  return (
    <main className="ca-board ca-queue" aria-label="Queue">
      <ListBar>
        <ListTitle count={waiting}>Queue</ListTitle>
        <QueueSettings queue={loading ? null : board?.queue} onOpen={onSettings} />
        <ListTools label="How Queue is listed">
          <ViewMenu label="How Queue is listed" settings={[rowsSetting(QUEUE_ROWS, lines, onLines)]} />
        </ListTools>
        {voice.on && platform() === 'mac' && (
          <Button size="sm" icon="waveform" className={cx('ca-queue-talk', talk && 'is-on')} title={talk ? 'You’re talking with your queue: shows its window' : 'Talk through your queue out loud, hands free: it says what waits, and does what you say'} onClick={() => void openCall(talk?.with ?? queueWith(project)).catch((e: unknown) => q.say(errorText(e)))}>
            {talk ? 'Talking' : 'Talk'}
          </Button>
        )}
      </ListBar>
      <div className="ca-board-body">
        {loading || !board ? (
          <Reading what="Reading what waits on you…" place="board" className="ca-board-loading" server />
        ) : (
          <div className="ca-board-list" role="listbox" tabIndex={0} aria-label="What waits on you" aria-activedescendant={shown ? domIdOf(shown) : undefined} onKeyDown={keys}>
            {rows.length === 0 && <p className="ca-board-empty">Nothing waits on you, and no session is at work.</p>}
            {queueSections(rows).map((s) => (
              <section key={`${s.id}:${s.rows[0].key}`} className="ca-bayblock">
                <SectionHeader label={s.label} count={s.rows.length} />
                <div className="ca-bay-lanes">
                  {s.rows.map((r) => (
                    <QueueRow key={r.key} r={r} q={q} slim={lines === 'one'} selected={r.key === shown} talking={r.key === talk?.queue?.at} />
                  ))}
                </div>
              </section>
            ))}
          </div>
        )}
      </div>
      {talk && <CallActs call={talk} onFailed={q.say} />}
      {board && !loading && <Foot board={board} project={project} now={q.now} setView={setView} />}
    </main>
  );
}

/** What a row says, whichever kind it is. */
interface Said {
  glyph: ReactNode;
  emblem?: ReactNode;
  title: string;
  project: string;
  /** Where it is, in words on two lines, and as its project's picture at the end of one. */
  place: string;
  tile: ReactNode;
  /** What it wants of you. */
  wants: string;
  since: string;
  ahead?: ReactNode;
  device?: ReactNode;
}

function saidOf(r: WindowRow, now: number): Said {
  if (r.kind === 'todo') {
    const { todo } = r;
    return { glyph: <TodoGlyph status="todo" />, title: todo.title || 'Untitled todo', project: todo.project, place: todo.callsign ?? '', tile: <ProjectTile project={todo.project} more={[todo.callsign]} />, wants: dueWants(todo.due, now), since: '' };
  }
  if (r.kind === 'review') {
    const { pr } = r;
    return { glyph: <PrGlyph pr={pr} />, title: pr.title, project: pr.project, place: pr.repo, tile: <ProjectTile project={pr.project} repo={pr.repo} more={[pr.head]} />, wants: prWhy(pr), since: ago(reviewSince(pr), now) };
  }
  const { lane, session: s } = r;
  return {
    glyph: <SessionGlyph s={s} />,
    emblem: <SessionEmblem emblem={s.emblem} of={s.key} />,
    title: s.title,
    project: lane.project,
    place: lane.callsign,
    tile: <Place lane={lane} session={s} />,
    wants: sessionWhy(s.detail, s.headline, now),
    since: ago(statusTime(s), now),
    ahead: <AheadChips of={s} now={now} brief />,
    device: lane.device && <DeviceBadge device={lane.device} now={now} />,
  };
}

/** On one line: what it is, what it wants of you in the room that's left, and at the end why it's
 *  ahead of the rest, the reply it offers and whose it is, as every list's one-line row ends
 *  (RowEnd.tsx). */
function SlimSaid({ said, reply }: { said: Said; reply: ReactNode }) {
  return (
    <span className="ca-lane-line1 ca-queuerow-title">
      {said.emblem}
      <span className="ca-lane-headline">{said.title}</span>
      <span className="ca-lane-detail" title={said.wants}>
        {said.wants}
      </span>
      <span className="ca-rowend">
        <span className="ca-rowend-words">{said.ahead}</span>
        {reply}
        {said.tile}
      </span>
    </span>
  );
}

/** On two: what it is and where, and under it what it wants of you. */
function FullSaid({ said }: { said: Said }) {
  return (
    <>
      <span className="ca-lane-line1 ca-queuerow-title">
        {said.emblem}
        <span className="ca-lane-headline">{said.title}</span>
        {said.place ? (
          <span className="ca-queuerow-place">
            <ProjectPrefix project={said.project} beside={[said.place]} />
            {said.place}
          </span>
        ) : (
          <ProjectTag project={said.project} />
        )}
        {(said.ahead || said.device) && (
          <span className="ca-chips">
            {said.ahead}
            {said.device}
          </span>
        )}
      </span>
      <span className="ca-lane-line2">
        <span className="ca-queuerow-wants" title={said.wants}>
          {said.wants}
        </span>
      </span>
    </>
  );
}

/** The reply suggested for a session, sent at a click. */
function ReplyPill({ text, onSend }: { text: string; onSend: () => void }) {
  return (
    <button
      type="button"
      className="ca-queuerow-reply"
      title={`Send “${text}” as your reply`}
      // It sends; it doesn't show the row.
      onMouseDown={(e) => {
        e.preventDefault();
        e.stopPropagation();
      }}
      onClick={onSend}
    >
      <Icon name="sparkles" size={12} />
      <span>{text}</span>
    </button>
  );
}

function QueueRow({ r, q, slim, selected, talking }: { r: WindowRow; q: WaitingList; slim: boolean; selected: boolean; talking: boolean }) {
  const said = saidOf(r, q.now);
  const text = r.kind === 'session' ? quickReply(r.session) : null;
  const reply = text && r.kind === 'session' && <ReplyPill text={text} onSend={() => q.reply(r.session, text)} />;
  return (
    <Row id={domIdOf(r.key)} selected={selected} className={cx('ca-lane is-item ca-queuerow', slim && 'is-slim', talking && 'is-talking')} onSelect={() => q.show(r.key)} onMenu={() => q.menu(r)}>
      <span className="ca-seg ca-seg-glyph">{said.glyph}</span>
      <span className="ca-seg ca-seg-main">{slim ? <SlimSaid said={said} reply={reply} /> : <FullSaid said={said} />}</span>
      {!slim && reply}
      <span className="ca-seg ca-seg-age">{said.since}</span>
    </Row>
  );
}

/** What isn't waiting, and where it is. */
function Foot({ board, project, now, setView }: { board: Board; project: string; now: number; setView: (view: View) => void }) {
  const n = queueFoot(board, project, now);
  const items: { n: number; words: string; to: View }[] = [
    { n: n.working, words: 'working', to: 'sessions' },
    { n: n.back.sessions + n.back.prs + n.back.todos, words: 'back from snooze today', to: n.back.sessions ? 'sessions' : n.back.prs ? 'prs' : 'todo' },
    { n: n.ready, words: n.ready === 1 ? 'todo ready' : 'todos ready', to: 'todo' },
  ];
  const some = items.filter((i) => i.n > 0);
  if (some.length === 0) return null;
  return (
    <footer className="ca-queue-foot">
      {some.map((i) => (
        <button key={i.words} type="button" className="ca-linkbtn" onClick={() => setView(i.to)}>
          <b>{i.n}</b> {i.words}
        </button>
      ))}
    </footer>
  );
}
