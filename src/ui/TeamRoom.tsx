// The Team view owns its detail pane. Opening a thread, a linked session or the
// member list keeps the channel and its unsent message mounted alongside it.
import { useState } from 'react';
import { strings, useStored } from '../stored';
import { locationOf, mine, online, people, person, personId, threadsOf, topicKey, topicLabel, type Discussion } from '../team';
import type { TeamMessage, TeamTopic } from '../types';
import { Button, Dialog, Icon, Row } from './primitives';
import { Face, Work, type RoomProps } from './ProjectTeam';
import { TeamMembers } from './TeamMembers';
import { TeamThread } from './TeamThread';

export type Picker = 'channel' | 'direct' | 'compose' | 'search';
export type Room = RoomProps & {
  saved: string[];
  save: (id: string) => void;
  groups: ReturnType<typeof threadsOf>;
  reply: (m: TeamMessage) => void;
};

export function TeamRoom(props: RoomProps) {
  const { view: v, place: { to, message, detail }, open } = props;
  const groups = threadsOf(v);
  const [saved, setSaved] = useStored('codealong.team-saved.' + v.room, strings, [] as string[]);
  const save = (id: string) => setSaved((ids) => ids.includes(id) ? ids.filter((x) => x !== id) : [...ids, id]);
  const child = props.place.sideReply && groups.byId.get(props.place.sideReply);
  const reply = (m: TeamMessage) => {
    const topic = locationOf(v, m);
    if (detail && detail !== 'members' && topicKey(topic) === topicKey(detail)) props.detail(detail, m.id);
    else open(topic, m.id, true);
  };
  const room: Room = { ...props, saved, save, groups, reply };
  const group = message ? groups.byId.get(message) : undefined;
  const thread = group && typeof to !== 'string' && topicKey(locationOf(v, group.root)) === topicKey(to) &&
    (props.place.thread || message !== group.root.id) ? group : undefined;
  const side = detail || thread;
  const close = () => child ? props.detail(detail) : detail ? props.detail() : open(to);
  return <div className="ca-team-layout">
    <div className="ca-team-main">
      <Heading {...room} />
      {to === 'work' ? <Work {...props} /> :
        typeof to === 'string' ? <Inbox key={to} {...room} /> :
        <TeamThread key={topicKey(to)} {...room} topic={to} focus={group?.root.id ?? message} />}
    </div>
    {side && <aside className="ca-team-detail">
      <header className="ca-team-head">
        <h2>{detail === 'members' ? 'Members & sharing' : detail && !child ? topicLabel(v, detail) : 'Thread'}</h2>
        {!detail && typeof to !== 'string' && <span>{topicLabel(v, to)}</span>}
        <Button className="ca-team-end" size="sm" variant="ghost" icon="x" title="Close panel" aria-label="Close panel" onClick={close} />
      </header>
      {detail === 'members' ? <TeamMembers {...room} /> :
        detail ? <>
          <div className="ca-team-context" hidden={!!child}><TeamThread key={'work' + topicKey(detail)} {...room} topic={detail} /></div>
          {child && <TeamThread key={'thread' + child.root.id} {...room} topic={detail} thread={child} />}
        </> :
        thread && typeof to !== 'string' && <TeamThread key={'thread' + thread.root.id} {...room} topic={to} thread={thread} focus={message} />}
    </aside>}
  </div>;
}

const titles = { inbox: 'Inbox', threads: 'Threads', work: 'Shared work', members: 'Members & sharing' };

function Heading({view: v, place: { to }, pick, detail}: Room) {
  const members = people(v);
  const dm = typeof to !== 'string' && to.kind === 'direct' && to.to;
  const status = !v.online ? v.replicated ? 'Offline · Saved here' : 'Offline · Messages will wait' :
    dm ? online(v, dm) ? 'Online' : 'Offline' : null;
  return <header className="ca-team-head">
    {dm && <Face view={v} id={dm} presence />}
    <h2>{typeof to === 'string' ? titles[to] : topicLabel(v, to)}</h2>
    {status && <span>{status}</span>}
    {dm ? <Icon name="lock" size={14} /> : <button type="button" className="ca-team-faces" aria-label="Show members" onClick={() => detail('members')}>
      {members.slice(0, 3).map((m) => <Face key={m.id} view={v} id={m.id} />)}<strong>{members.length}</strong>
    </button>}
    <Button className="ca-team-search" size="sm" variant="ghost" icon="search" title="Search messages" aria-label="Search messages" onClick={() => pick('search')} />
    <Button size="sm" variant="ghost" icon="pencil" title="New message" aria-label="New message" onClick={() => pick('compose')} />
    <Button size="sm" variant="ghost" icon="info-circle" title="Members & sharing" aria-label="Members & sharing" onClick={() => detail('members')} />
  </header>;
}

function Results({view: v, rows, open, threads}: Pick<RoomProps, 'view' | 'open'> & {
  rows: TeamMessage[]; threads?: Map<string, Discussion>;
}) {
  const unread = new Set(v.unread);
  return <>
    {!rows.length && <p>No messages here yet.</p>}
    {rows.map((m) => {
      const topic = locationOf(v, m);
      const count = threads?.get(m.id)?.replies.length;
      return <Row key={m.id} className="ca-team-row">
        <button className="ca-team-result" type="button" onClick={() => open(topic, m.id, !!threads)}>
          <Face view={v} id={m.author} />
          <span><strong>{unread.has(m.id) && '● '}{person(v, m.author)} · {topicLabel(v, topic)}</strong>
            <p>{m.post.body}</p>
            {count && <span>{count} {count === 1 ? 'reply' : 'replies'}</span>}
          </span>
          <time>{new Date(m.at).toLocaleDateString()}</time>
        </button>
      </Row>;
    })}
  </>;
}

function Inbox({view: v, open, change, busy, place, saved, groups}: Room) {
  const [filter, setFilter] = useState('All');
  const threads = place.to === 'threads';
  const rows = threads ? groups.discussions.filter((g) => g.replies.length).sort((a, b) => b.latest - a.latest).map((g) => g.root) :
    v.messages.filter((m) => filter === 'Mentions' ? m.post.mention.some((id) => mine(v, id)) :
      filter === 'Saved' ? saved.includes(m.id) : filter === 'Direct' ? m.post.topic.kind === 'direct' : true).reverse();
  return <section className="ca-team-page">
    {!threads && <div className="ca-team-line">
      {['All', 'Mentions', 'Saved', 'Direct'].map((f) => <Button key={f} size="sm" variant="ghost" aria-pressed={filter === f} onClick={() => setFilter(f)}>{f}</Button>)}
      <Button className="ca-team-end" size="sm" disabled={busy || !v.unread.length} onClick={() => void change({kind: 'seen', ids: v.unread})}>Mark all read</Button>
    </div>}
    <Results rows={rows} view={v} open={open} threads={threads ? groups.byId : undefined} />
  </section>;
}

const label = {channel: 'New channel', compose: 'New message', direct: 'New direct message', search: 'Search messages'};

export function TeamPicker({picker, close, view: v, open, busy, change, error}: RoomProps & {
  picker: Picker; close: () => void; error: string;
}) {
  const [query, setQuery] = useState('');
  const channel = picker === 'channel';
  const search = picker === 'search';
  const matches = (s: string) => s.toLowerCase().includes(query.trim().toLowerCase());
  const destinations: TeamTopic[] = [
    ...picker === 'compose' ? v.channels.map((name): TeamTopic => ({kind: 'channel', name})) : [],
    ...people(v).filter((m) => !mine(v, m.id)).map((m): TeamTopic => ({kind: 'direct', to: personId(v, m.id)})),
  ];
  const rows = search ? v.messages.filter((m) => matches([m.post.body, person(v, m.author), topicLabel(v, locationOf(v, m))].join(' '))).reverse() : [];
  async function create() {
    if (!busy && query.trim() && await change({ kind: 'channel', name: query }) !== false)
      open({kind: 'channel', name: query.trim().replace(/^#+/, '').toLowerCase()});
  }
  return <Dialog lifted title={label[picker]} onClose={close} className="ca-team ca-team-picker" onSubmit={channel ? create : undefined}
    foot={channel ? <Button variant="primary" type="submit" disabled={busy || !query.trim()}>Create channel</Button> : null}>
    <input type={channel ? 'text' : 'search'} autoFocus aria-label={label[picker]} placeholder={channel ? 'Channel name' : search ? 'Search team messages' : 'Find a conversation'} value={query} onChange={(e) => setQuery(e.target.value)} />
    {error && <p role="alert">{error}</p>}
    {search && <Results view={v} open={open} rows={rows} />}
    {!search && !channel && <>
      {destinations.filter((t) => matches(topicLabel(v, t))).map((t) => <Button key={topicKey(t)} variant="ghost" onClick={() => open(t)}>{topicLabel(v, t)}</Button>)}
      {!destinations.length && <Button onClick={() => open('members')}>Members &amp; sharing</Button>}
    </>}
  </Dialog>;
}
