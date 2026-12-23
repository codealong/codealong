// The conversation a row of Team's Inbox or Threads opens, beside the list: a strip as over every
// panel (Save, Next, away), what it is and who's in it, then the conversation with its own box
// (TeamThread.tsx). It's read once it shows here, as on its own page, which Open goes to.
import { useEffect } from 'react';
import { useLatest } from '../latest';
import { queueKey } from '../queue';
import { locationOf, mine, person, threadsOf, topicKey, topicLabel } from '../team';
import type { TeamMessage, TeamTopic } from '../types';
import { ProjectTag, type RoomProps } from './ProjectTeam';
import { Button } from './primitives';
import { QueueStrip } from './SessionPanel';
import type { Room } from './TeamRoom';
import { TopicMark, type TeamRow } from './TeamRows';
import { TeamThread } from './TeamThread';

const OPEN: Record<TeamTopic['kind'], string> = { channel: 'Open channel', direct: 'Open', pull: 'Open', session: 'Open session' };

export function TeamPane({ room, others, next, show }: { room: RoomProps; others: number; next: TeamRow | undefined; show: (r: TeamRow) => void }) {
  const { view: v, project, place, open, peek, saved, save } = room;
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
  const isSaved = !!message && saved.includes(message);
  const about = detail ?? to;
  const threaded = detail ? child : thread;
  const title = threaded ? `Thread ${about.kind === 'direct' ? 'with' : 'in'} ${topicLabel(v, about)}` : topicLabel(v, about);
  const who = threaded && [...new Set([threaded.root, ...threaded.replies].map((m) => (mine(v, m.author) ? 'You' : person(v, m.author))))];
  return (
    <aside className="ca-team-detail ca-teampane" aria-label={title}>
      <QueueStrip of="this conversation" say={others ? `${others} more unread` : 'Nothing else unread'}
        back={detail && (child ? { label: topicLabel(v, detail), onBack: () => room.detail(detail) } : { label: thread ? 'Thread' : label, onBack: () => room.detail() })}
        buttons={message ? [{ label: isSaved ? 'Unsave' : 'Save', title: isSaved ? 'Take it out of Saved' : 'Keep it under Saved, in View', run: () => save(message) }] : []}
        queue={next && { next: { title: topicLabel(next.room.view, next.topic) }, onNext: () => show(next) }}
        hotkeys={{ onClose: () => peek(), nowhere: 'Nothing else is unread' }} />
      <header className="ca-teampane-head">
        <div className="ca-teampane-title">
          <span className="ca-teamrow-mark"><TopicMark room={room} topic={about} /></span>
          <h2>{title.replace(/^#/, '')}</h2>
          <Button size="sm" onClick={() => (detail ? open(detail, child?.root.id, !!child) : open(to, message, !!thread))}>{OPEN[about.kind]}</Button>
        </div>
        <div className="ca-teampane-meta">
          <ProjectTag project={project} />
          {threaded && <span>{threaded.replies.length} {threaded.replies.length === 1 ? 'reply' : 'replies'}</span>}
          {who && <span>{who.join(', ')}</span>}
        </div>
      </header>
      {detail && child ? <TeamThread key={`thread${child.root.id}`} {...props} topic={detail} thread={child} /> :
        detail ? <TeamThread key={`work${topicKey(detail)}`} {...props} topic={detail} /> :
        thread ? <TeamThread key={`thread${thread.root.id}`} {...props} topic={to} thread={thread} focus={message} /> :
        <TeamThread key={topicKey(to) + (single ?? '')} {...props} topic={to} focus={single} />}
    </aside>
  );
}
