// The conversation a row of Team's Inbox or Threads opens, beside the list: a head as over every
// panel (what it is, then Save, Open, Next, away), who's in it, then the conversation with its own box
// (TeamThread.tsx). It's read once it shows here, as on its own page, which Open goes to.
import { useEffect } from 'react';
import { useLatest } from '../latest';
import { queueKey } from '../queue';
import { locationOf, mine, person, threadsOf, topicKey, topicLabel, type Discussion } from '../team';
import { botAnswer } from '../teamMentions';
import type { TeamMessage, TeamTopic, TeamView } from '../types';
import { ProjectTag, type RoomProps } from './ProjectTeam';
import type { PanelHeadOf } from './PanelHead';
import { QueueStrip } from './SessionPanel';
import type { Room } from './TeamRoom';
import { TopicMark, type TeamRow } from './TeamRows';
import { TeamThread } from './TeamThread';
import { useEscape } from './useDismiss';

const OPEN: Record<TeamTopic['kind'], string> = { channel: 'Open channel', direct: 'Open', pull: 'Open', session: 'Open session' };

/** What a pane beside a list or a conversation shows, in words. */
export const paneTitle = (v: TeamView, topic: TeamTopic, thread?: Discussion) =>
  thread ? `Thread ${topic.kind === 'direct' ? 'with' : 'in'} ${topicLabel(v, topic)}` : topicLabel(v, topic);

/** What a pane's head names (PanelHead.tsx): what it shows, by its mark and its words. */
export const paneHead = (room: Pick<RoomProps, 'view'>, topic: TeamTopic, thread?: Discussion): PanelHeadOf => {
  const title = paneTitle(room.view, topic, thread);
  return { mark: <span className="ca-teamrow-mark"><TopicMark room={room} topic={topic} /></span>, name: <h2 title={title}>{title.replace(/^#/, '')}</h2> };
};

/** Under a pane's head: its project and, for a thread, how long it is and who's in it. */
export function PaneMeta({ room, thread }: { room: RoomProps; thread?: Discussion }) {
  const { view: v, project } = room;
  const who = thread && [...new Set([thread.root, ...thread.replies].map((m) => botAnswer(m)?.name ?? (mine(v, m.author) ? 'You' : person(v, m.author))))];
  return (
    <header className="ca-teampane-head">
      <div className="ca-teampane-meta">
        <ProjectTag project={project} />
        {thread && <span>{thread.replies.length} {thread.replies.length === 1 ? 'reply' : 'replies'}</span>}
        {who && <span>{who.join(', ')}</span>}
      </div>
    </header>
  );
}

/** The head's Save, for the message a pane was opened at. */
export const saveButton = ({ saved, save }: RoomProps, id: string) => saved.includes(id)
  ? { label: 'Unsave', headIcon: 'pinned', title: 'Take it out of Saved', run: () => save(id) }
  : { label: 'Save', headIcon: 'pin', title: 'Keep it under Saved, in View', run: () => save(id) };

export function TeamPane({ room, others, next, show }: { room: RoomProps; others: number; next: TeamRow | undefined; show: (r: TeamRow) => void }) {
  const { view: v, place, open, peek } = room;
  const { to, message, detail } = place;
  const step = useLatest(next && !room.covered ? () => show(next) : undefined);
  useEffect(() => {
    // Ahead of the window's own keys, whose Next is for the sessions and PRs waiting on you.
    const onKey = (e: KeyboardEvent) => {
      if (queueKey(e) !== 'next' || !step.current) return;
      e.preventDefault();
      e.stopPropagation();
      step.current();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [step]);
  // From its reply box too: the list's own Esc is only for a keyboard on its rows.
  useEscape(() => peek(), !room.covered);
  if (typeof to === 'string') return null;
  const groups = threadsOf(v);
  const group = message ? groups.byId.get(message) : undefined;
  const thread = place.thread ? group : undefined;
  // A thread of the linked PR's, over it.
  const child = detail && place.sideReply ? groups.byId.get(place.sideReply) : undefined;
  // Replying shows the thread here too, in the discussion the message is in: the linked one's
  // stays in it, as on a conversation's own page (TeamRoom.tsx).
  const reply = (m: TeamMessage) => {
    const topic = locationOf(v, m);
    if (detail && topicKey(topic) === topicKey(detail)) room.detail(detail, m.id);
    else peek({ key: place.peek!, topic, message: m.id, thread: true });
  };
  // A row that stands for one message (Saved, Mentions) shows it; a conversation's follows the latest.
  const single = place.peek?.startsWith('message:') ? message : undefined;
  const props: Room = { ...room, groups, reply };
  const label = topicLabel(v, to);
  const about = detail ?? to;
  const threaded = detail ? child : thread;
  const title = paneTitle(v, about, threaded);
  return (
    <aside className="ca-team-detail ca-teampane" aria-label={title}>
      <QueueStrip of="this conversation" say={others ? `${others} more unread` : 'Nothing else unread'}
        back={detail && (child ? { label: topicLabel(v, detail), onBack: () => room.detail(detail) } : { label: thread ? 'Thread' : label, onBack: () => room.detail() })}
        buttons={[...message ? [saveButton(room, message)] : [], { label: OPEN[about.kind], inHead: 'main', title: 'Show it on a page of its own', run: () => (detail ? open(detail, child?.root.id, !!child) : open(to, message, !!thread)) }]}
        queue={next && { next: { title: topicLabel(next.room.view, next.topic) }, onNext: () => show(next) }}
        hotkeys={{ onClose: () => peek(), nowhere: 'Nothing else is unread' }} head={paneHead(room, about, threaded)} />
      <PaneMeta room={room} thread={threaded} />
      {detail && child ? <TeamThread key={`thread${child.root.id}`} {...props} topic={detail} thread={child} /> :
        detail ? <TeamThread key={`work${topicKey(detail)}`} {...props} topic={detail} /> :
        thread ? <TeamThread key={`thread${thread.root.id}`} {...props} topic={to} thread={thread} focus={message} /> :
        <TeamThread key={topicKey(to) + (single ?? '')} {...props} topic={to} focus={single} />}
    </aside>
  );
}
