// The main window's Queue page (`[experimental] queue`): everything that waits on you as one list,
// beside the one you're on. What waits is Sessions', PRs' and Todo's apart; here it's in the order
// every window works through it (`[queue]`), each row saying what it wants of you, and a reply
// another session suggested a click away. The one shown is a card, as in the waiting window, and
// goes on to the next as it's dealt with (WaitingWork.tsx, whose list this is). Talk goes through it
// out loud (queueTalk.ts), the page and the talk on one row. With nothing waiting it lists the
// sessions at work. What's listed and counted is queueView.ts's.

import { useEffect, type KeyboardEvent, type ReactNode } from 'react';
import { openCall, type Reveal } from '../api';
import { dueWords } from '../due';
import { ago } from '../format';
import { sessionWhy } from '../lanes';
import { useVoice } from '../listening';
import type { View } from '../mainViews';
import { bare, platform } from '../platform';
import { queueWith, useFollowTalk, useQueueTalk } from '../queueTalk';
import { errorText } from '../report';
import { queueFoot, queueListed, queueSections, quickReply } from '../queueView';
import { reviewSince, statusTime, type WindowRow } from '../quick';
import type { Board, DevicesView, Lane } from '../types';
import { CallActs } from './CallActs';
import { DeviceBadge } from './DeviceBadge';
import { ListBar, ListTitle } from './ListBar';
import { Button, cx, Icon, Row, SectionHeader, SessionEmblem, SessionGlyph } from './primitives';
import { PrGlyph } from './PrsView';
import { ProjectPrefix, ProjectTag } from './ProjectSaid';
import { prWhy } from './QuickRows';
import { AheadChips } from './RaisedChips';
import { Resizer } from './Resizer';
import { Reading } from './Tip';
import { TodoGlyph } from './TodoBits';
import { WaitingWork, type WaitingList } from './WaitingWork';

interface QueuePageProps {
  engineBoard: Board | null;
  board: Board | null;
  devices: DevicesView | null;
  deviceLanes: Lane[];
  /** The project shown, or all of them. */
  project: string;
  loading: boolean;
  /** Shows something in the view it belongs to. */
  reveal: (r: Reveal) => void;
  setView: (view: View) => void;
  onResize: (width: number | null) => void;
}

export function QueuePage({ engineBoard, board, devices, deviceLanes, project, loading, reveal, setView, onResize }: QueuePageProps) {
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
          <QueueList q={q} project={project} loading={loading} setView={setView} />
          {/* Until the board is read there's no card either: the list takes its room, saying so. */}
          {!loading && <Resizer panel="after" cssVar="--panel-w" onResize={onResize} />}
        </>
      )}
    />
  );
}

const domIdOf = (key: string) => `ca-queue-${key}`;

function QueueList({ q, project, loading, setView }: { q: WaitingList; project: string; loading: boolean; setView: (view: View) => void }) {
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
  // However it came to be shown: from the list, or from the card, going on to the next.
  useEffect(() => {
    if (shown) document.getElementById(domIdOf(shown))?.scrollIntoView({ block: 'nearest' });
  }, [shown]);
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
                    <QueueRow key={r.key} r={r} q={q} selected={r.key === shown} talking={r.key === talk?.queue?.at} />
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
  title: ReactNode;
  project: string;
  place: string;
  /** What it wants of you. */
  wants: string;
  since: string;
  chips?: ReactNode;
}

function saidOf(r: WindowRow, now: number): Said {
  if (r.kind === 'todo') {
    const due = r.todo.due ? dueWords(r.todo.due, now)?.text : undefined;
    return { glyph: <TodoGlyph status="todo" />, title: r.todo.title || 'Untitled todo', project: r.todo.project, place: r.todo.callsign ?? '', wants: 'Nobody is on it', since: due ?? '' };
  }
  if (r.kind === 'review') {
    return { glyph: <PrGlyph pr={r.pr} />, title: r.pr.title, project: r.pr.project, place: r.pr.repo, wants: prWhy(r.pr), since: ago(reviewSince(r.pr), now) };
  }
  const s = r.session;
  return {
    glyph: <SessionGlyph s={s} />,
    title: (
      <>
        <SessionEmblem emblem={s.emblem} of={s.key} />
        {s.title}
      </>
    ),
    project: r.lane.project,
    place: r.lane.callsign,
    wants: sessionWhy(s.detail, s.headline, now),
    since: ago(statusTime(s), now),
    chips: (
      <>
        <AheadChips of={s} now={now} brief />
        {r.lane.device && <DeviceBadge device={r.lane.device} now={now} />}
      </>
    ),
  };
}

function QueueRow({ r, q, selected, talking }: { r: WindowRow; q: WaitingList; selected: boolean; talking: boolean }) {
  const said = saidOf(r, q.now);
  const reply = r.kind === 'session' ? quickReply(r.session) : null;
  return (
    <Row id={domIdOf(r.key)} selected={selected} className={cx('ca-lane is-item ca-queuerow', talking && 'is-talking')} onSelect={() => q.show(r.key)} onMenu={() => q.menu(r)}>
      <span className="ca-seg ca-seg-glyph">{said.glyph}</span>
      <span className="ca-seg ca-seg-main">
        <span className="ca-lane-line1 ca-queuerow-title">
          <span className="ca-lane-headline">{said.title}</span>
          {said.place ? (
            <span className="ca-queuerow-place">
              <ProjectPrefix project={said.project} beside={[said.place]} />
              {said.place}
            </span>
          ) : (
            <ProjectTag project={said.project} />
          )}
          {said.chips && <span className="ca-chips">{said.chips}</span>}
        </span>
        <span className="ca-lane-line2">
          <span className="ca-queuerow-wants" title={said.wants}>
            {said.wants}
          </span>
        </span>
      </span>
      {reply && r.kind === 'session' && (
        <button
          type="button"
          className="ca-queuerow-reply"
          title={`Send “${reply}” as your reply`}
          // It sends; it doesn't show the row.
          onMouseDown={(e) => {
            e.preventDefault();
            e.stopPropagation();
          }}
          onClick={() => q.reply(r.session, reply)}
        >
          <Icon name="sparkles" size={12} />
          <span>{reply}</span>
        </button>
      )}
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
