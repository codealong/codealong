// A row of Team's Inbox, Threads or message search: whether it's unread, the channel, person or PR
// it's in, who said what last, and its replies, project and age. In Threads it's named by the
// message the thread began with, since every row there is a thread. The rules for which rows there
// are, and their days, are team.ts's.
import { ago } from '../format';
import { dayLabel, mine, person, topicLabel, type InboxRow } from '../team';
import { botAnswer } from '../teamMentions';
import type { TeamTopic } from '../types';
import { BotMark, Face, ProjectTag, type RoomProps } from './ProjectTeam';
import { cx, Icon, Row } from './primitives';
import { useSaysProject } from './RowEnd';

export type TeamRow = InboxRow & { room: RoomProps };
/** The key a row has among every project's: ids are only a room's own. */
export const rowKey = (r: TeamRow) => `${r.room.view.room}:${r.key}`;
export const rowId = (r: TeamRow) => `team-row-${rowKey(r)}`;

export interface Day { label: string; rows: TeamRow[] }

export function byDay(rows: TeamRow[], now: number): Day[] {
  const days = new Map<string, TeamRow[]>();
  for (const row of rows) {
    const label = dayLabel(row.m.at, now);
    days.set(label, [...(days.get(label) ?? []), row]);
  }
  return Array.from(days, ([label, inDay]) => ({ label, rows: inDay }));
}

/** What a conversation is, as its row and its panel mark it: a channel's #, a person's face, a PR. */
export function TopicMark({ room, topic }: { room: Pick<RoomProps, 'view'>; topic: TeamTopic }) {
  if (topic.kind === 'direct') return <Face view={room.view} id={topic.to} />;
  if (topic.kind === 'channel') return <span className="ca-teamrow-hash" aria-hidden="true">#</span>;
  return <Icon name={topic.kind === 'pull' ? 'pr' : 'terminal'} size={14} />;
}

const replies = (n: number) => `${n} ${n === 1 ? 'reply' : 'replies'}`;

export function MessageRow({ row, now, threads = false, selected = false, onSelect, onOpen }: {
  row: TeamRow; now: number; threads?: boolean; selected?: boolean; onSelect?: () => void; onOpen: () => void;
}) {
  const { room, m, topic, thread, root, fresh } = row;
  const { view: v, project } = room;
  const saysProject = useSaysProject();
  const bot = botAnswer(m);
  const where = topic.kind === 'channel' ? topic.name : topicLabel(v, topic);
  const who = bot ? bot.name : mine(v, m.author) ? 'You' : person(v, m.author);
  // In a direct message only what you said needs a name: the rest is theirs, whose row it is.
  const said = topic.kind === 'direct' && !bot && who !== 'You' && !threads ? '' : `${who}: `;
  const rootBot = botAnswer(root);
  const place = topic.kind === 'channel' ? `#${where}` : where;
  const words = [threads && place, thread && row.replies > 0 && replies(row.replies)].filter(Boolean).join(' · ');
  return (
    <Row id={rowId(row)} className={cx('ca-lane', 'is-item', 'is-slim', 'ca-teamrow', fresh && 'is-unread')} selected={selected}
      label={[fresh && 'Unread', thread ? `Thread in ${place}` : place, `${who}: ${m.post.body}`, project].filter(Boolean).join(', ')}
      onSelect={onSelect} onClick={onSelect ? undefined : onOpen} onOpen={onSelect ? onOpen : undefined}>
      <div className="ca-seg ca-seg-glyph">{fresh && <i className="ca-teamrow-dot" title="Unread" />}</div>
      <div className="ca-seg ca-seg-main">
        <div className="ca-lane-line1">
          <span className="ca-teamrow-mark">{!threads ? <TopicMark room={room} topic={topic} /> : rootBot ? <BotMark view={v} id={rootBot.id} /> : <Face view={v} id={root.author} />}</span>
          <span className="ca-lane-headline">{threads ? root.post.body : where}</span>
          <span className="ca-lane-detail">{said}{m.post.body}</span>
          <span className="ca-rowend">
            <span className="ca-rowend-words">{words && <span className="ca-rowend-word">{words}</span>}</span>
            {saysProject && <ProjectTag project={project} bare />}
          </span>
        </div>
      </div>
      <time className="ca-seg ca-seg-age" title={new Date(m.at).toLocaleString()}>{ago(m.at, now)}</time>
    </Row>
  );
}
