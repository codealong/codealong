// The conversation a row of Team's Inbox or Threads opens, beside the list: a strip as over every
// panel (Save, Next, away), what it is and who's in it, then the conversation with its own box
// (TeamThread.tsx). It's read once it shows here, as on its own page, which Open goes to.
import { useEffect } from 'react';
import { useLatest } from '../latest';
import { queueKey } from '../queue';
import { mine, person, threadsOf, topicKey, topicLabel } from '../team';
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
  // A reply picked in a channel shown here shows its thread here too.
  const reply = (m: TeamMessage) => peek({ key: place.peek!, topic: to, message: m.id, thread: true });
  const props: Room = { ...room, groups, reply };
  const label = topicLabel(v, to);
  const isSaved = !!message && saved.includes(message);
  const title = detail ? topicLabel(v, detail) : thread ? `Thread ${to.kind === 'direct' ? 'with' : 'in'} ${label}` : label;
  const who = thread && [...new Set([thread.root, ...thread.replies].map((m) => (mine(v, m.author) ? 'You' : person(v, m.author))))];
  return (
    <aside className="ca-team-detail ca-teampane" aria-label={title}>
      <QueueStrip of="this conversation" say={others ? `${others} more unread` : 'Nothing else unread'}
        back={detail ? { label: thread ? 'Thread' : label, onBack: () => room.detail() } : undefined}
        buttons={message ? [{ label: isSaved ? 'Unsave' : 'Save', title: isSaved ? 'Take it out of Saved' : 'Keep it under Saved, in View', run: () => save(message) }] : []}
        queue={next && { next: { title: topicLabel(next.room.view, next.topic) }, onNext: () => show(next) }}
        hotkeys={{ onClose: () => peek(), nowhere: 'Nothing else is unread' }} />
      <header className="ca-teampane-head">
        <div className="ca-teampane-title">
          <span className="ca-teamrow-mark"><TopicMark room={room} topic={detail ?? to} /></span>
          <h2>{title.replace(/^#/, '')}</h2>
          <Button size="sm" onClick={() => (detail ? open(detail) : open(to, message, !!thread))}>{OPEN[(detail ?? to).kind]}</Button>
        </div>
        <div className="ca-teampane-meta">
          <ProjectTag project={project} />
          {thread && !detail && <span>{thread.replies.length} {thread.replies.length === 1 ? 'reply' : 'replies'}</span>}
          {who && !detail && <span>{who.join(', ')}</span>}
        </div>
      </header>
      {detail ? <TeamThread key={`work${topicKey(detail)}`} {...props} topic={detail} /> :
        thread ? <TeamThread key={`thread${thread.root.id}`} {...props} topic={to} thread={thread} focus={message} /> :
        <TeamThread key={topicKey(to)} {...props} topic={to} />}
    </aside>
  );
}
