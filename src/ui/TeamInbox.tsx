// Merging happens only in the list. Every button keeps the source room's
// callbacks, even if the same person or channel appears in another project.
import { useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react';
import { inboxFilters, inboxRows, mine, pending, people, person, topicLabel, type InboxFilter, type TeamList } from '../team';
import type { TeamTopic } from '../types';
import { Button, cx, Dialog, Icon, Row, Seg, Select, Tabs } from './primitives';
import { TeamTodos } from './TeamTodos';
import { BotMark, Face, ProjectTag, type RoomProps } from './ProjectTeam';
import { botAnswer } from '../teamMentions';
import { TeamRoom } from './TeamRoom';

export type Picker = 'channel' | 'direct' | 'compose' | 'search';
interface Overview {
  all: boolean;
  rooms: RoomProps[];
  list: TeamList;
  /** Shows another of Team's pages: its tabs, Inbox and Threads. */
  browse: (list: TeamList) => void;
  filter: InboxFilter;
  setFilter: (f: InboxFilter) => void;
  mask: string;
  setMask: (name: string) => void;
  scroll: RefObject<number>;
  pick: (picker: Picker, rooms: string[]) => void;
}

interface Content extends Overview {
  current?: RoomProps;
  errors: string[];
  waiting: string[];
  manage: (project: string) => void;
  setup: ReactNode;
  loading: boolean;
  add: () => void;
  available: boolean;
}

export function TeamContent(props: Content) {
  const {current, all, waiting, rooms, manage, setup, loading, errors, add, available} = props;
  return <>
    {errors.map((e) => <div key={e} role="alert" className="ca-team-callout">{e}</div>)}
    {all && waiting.map((p) => <div key={p} className="ca-team-callout">
      {p} · Waiting for the host <Button size="sm" onClick={() => manage(p)}>View request</Button>
    </div>)}
    {current ? <TeamRoom {...current} key={current.view.room} /> :
      rooms.length && props.list === 'todos' ? <TeamTodos rooms={rooms} all={all} mask={props.mask} setMask={props.setMask} /> :
      rooms.length ? <OverviewPage {...props} /> :
      <div className="ca-team-setup">{setup ?? <div className="ca-team-page">
        {loading ? <p>Loading…</p> : <>
          <h2>Project teams</h2>
          {available ? <><p>Choose a project to share work and start a conversation.</p>
            <Button variant="primary" onClick={add}>Start or join a team</Button></> :
            <p>{waiting.length ? 'Your team will appear here after approval.' : 'Add a project in Settings to get started.'}</p>}
        </>}
      </div>}</div>}
  </>;
}

/** Team's own pages, as tabs across the top of its page: the sidebar holds its channels and
 *  people. The team's todos are Todo's, by its Personal | Team switch. */
const TEAM_TABS = [
  { id: 'inbox' as const, label: 'Inbox', title: 'The latest message in each conversation' },
  { id: 'threads' as const, label: 'Threads', title: 'Conversations with replies' },
];

function OverviewPage({rooms, all, list, browse, filter, setFilter, mask, setMask, scroll, pick}: Overview) {
  const restricted = all && !!mask;
  const visible = restricted ? rooms.filter((r) => r.project === mask) : rooms;
  const first = visible[0];
  const unread = visible.reduce((count, r) => count + r.view.unread.length, 0);
  const viewport = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = viewport.current;
    if (!el) return;
    el.scrollTop = scroll.current;
    return () => { scroll.current = el.scrollTop; };
  }, [scroll]);
  const open = (kind: Picker) => pick(kind, visible.map((r) => r.view.room));
  return <div className="ca-team-main">
    <header className="ca-team-head ca-team-toolbar">
      <Tabs className="ca-listtabs ca-team-tabs" label="Team" idBase="ca-teamtabs" tabs={TEAM_TABS} value={list === 'threads' ? 'threads' : 'inbox'} onPick={browse} />
      {all && <Select className="ca-team-filter" label="Filter by project" value={mask} onPick={setMask} options={[
        {id: '', label: 'All teams'}, ...!first ? [{id: mask, label: mask}] : [], ...rooms.map((r) => ({id: r.project, label: r.project})),
      ]} />}
      {first && list === 'inbox' && <div className="ca-team-filters">
        <Seg label="Inbox" options={inboxFilters.map((id) => ({id, label: id}))} value={filter} onPick={setFilter} />
        {all && !restricted ? <span>{unread} unread</span> :
          <Button size="sm" variant="ghost" icon="check" disabled={first.busy || !unread} onClick={() => void first.change({kind: 'seen', ids: first.view.unread})}>Mark all read</Button>}
      </div>}
      <Button className="ca-team-search ca-team-end" size="sm" variant="ghost" icon="search" title="Search messages" aria-label="Search messages" disabled={!first} onClick={() => open('search')} />
      <Button size="sm" variant="ghost" icon="pencil" aria-label="New message" disabled={!first} onClick={() => open('compose')}>New message</Button>
      {first && (!all || restricted) && <Button size="sm" variant="ghost" icon="settings" title="Team settings" aria-label="Team settings" onClick={() => first.settings()}>{pending(first.view) || null}</Button>}
    </header>
    <div className="ca-team-inbox" ref={viewport} role="tabpanel" id={`ca-teamtabs-${list}`} aria-labelledby={`ca-teamtabs-${list}-tab`}>
      {!first ? <p className="ca-team-empty">This team is unavailable. Choose another project above.</p> :
        <Results rooms={visible} filter={filter} threads={list === 'threads'} />}
    </div>
  </div>;
}

type Result = ReturnType<typeof inboxRows>[number] & {room: RoomProps};
function ResultRow({row}: {row: Result}) {
  const {room, m, fresh, topic, thread, replies} = row;
  const {view, open, saved, save} = room;
  const pinned = saved.includes(m.id);
  const bot = botAnswer(m);
  const date = new Date(m.at);
  return <Row className={cx('ca-team-entry', fresh && 'is-unread')}>
    <button className="ca-team-result" type="button" onClick={() => open(topic, m.id, thread)}>
      {bot ? <BotMark view={view} id={bot.id} /> : <Face view={view} id={m.author} />}
      <span>
        <span className="ca-team-source">
          <ProjectTag project={room.project} />
          {topic.kind === 'direct' && <Icon name="lock" size={13} />}
          <span>{thread && 'Thread in '}{topic.kind === 'direct' && 'DM · '}{topicLabel(view, topic)}</span>
          {thread && replies > 0 && <span>{replies} {replies === 1 ? 'reply' : 'replies'}</span>}
        </span>
        <span className="ca-team-summary"><strong>{bot ? bot.name : mine(view, m.author) ? 'You' : person(view, m.author)}</strong> {m.post.body}</span>
      </span>
      <time title={date.toLocaleString()}>{date.toLocaleTimeString([], {hour: 'numeric', minute: '2-digit'})}</time>
    </button>
    <Button variant="ghost" size="sm" icon={pinned ? 'pinned' : 'pin'} aria-pressed={pinned}
      aria-label={pinned ? 'Remove from Saved' : 'Save in Inbox'} onClick={() => save(m.id)} />
  </Row>;
}

function Results({rooms, filter = 'All', threads = false, search}: {
  rooms: RoomProps[]; filter?: InboxFilter; threads?: boolean; search?: string;
}) {
  const rows = rooms.flatMap((room) => inboxRows(room.view, filter, room.saved, threads, search).map((r) => ({...r, room})))
    .sort((a,b) => b.m.at - a.m.at);
  const today = new Date().toDateString();
  const days = new Map<string, Result[]>();
  for (const row of rows) {
    const key = new Date(row.m.at).toDateString();
    if (!days.has(key)) days.set(key, []);
    days.get(key)!.push(row);
  }
  if (!rows.length) return <p className="ca-team-empty">{filter === 'Unread' ? 'You’re caught up.' : 'No matching messages.'}</p>;
  return <>{Array.from(days, ([day, items]) => <section key={day}>
    <div className="ca-label">{day === today ? 'Today' : new Date(items[0].m.at).toLocaleDateString()}</div>
    {items.map((row) => <ResultRow key={row.room.view.room + ':' + row.m.id} row={row} />)}
  </section>)}</>;
}

const label = {channel: 'New channel', compose: 'New message', direct: 'New direct message', search: 'Search messages'};

function Destinations({room, compose, query}: {room: RoomProps; compose: boolean; query: string}) {
  const {view: v, open, project} = room;
  const destinations: TeamTopic[] = [
    ...compose ? v.channels.map((name): TeamTopic => ({kind: 'channel', name})) : [],
    ...people(v).filter((m) => !mine(v, m.id)).map((m): TeamTopic => ({kind: 'direct', to: m.id})),
  ];
  const shown = destinations.filter((t) => (project + ' ' + topicLabel(v, t)).toLowerCase().includes(query.toLowerCase().trim()));
  if (!shown.length && query) return null;
  return <section className="ca-team-destinations">
    <ProjectTag project={project} />
    {shown.map((t) => <Button key={JSON.stringify(t)} variant="ghost" onClick={() => open(t)}>
      {t.kind === 'direct' && <Face view={v} id={t.to} />}{topicLabel(v, t)}
    </Button>)}
    {!destinations.length && <Button onClick={() => room.settings()}>Team settings</Button>}
  </section>;
}

export function TeamPicker({picker, close, rooms, error}: {
  picker: Picker; close: () => void; rooms: RoomProps[]; error: string;
}) {
  const [query, setQuery] = useState('');
  const {busy, change, open, project} = rooms[0];
  const channel = picker === 'channel';
  const search = picker === 'search';
  async function create() {
    if (!busy && query.trim() && await change({ kind: 'channel', name: query }) !== false)
      open({kind: 'channel', name: query.trim().replace(/^#+/, '').toLowerCase()});
  }
  return <Dialog lifted title={label[picker] + (rooms.length === 1 ? ' · ' + project : '')} onClose={close} className="ca-team ca-team-picker" onSubmit={channel ? create : undefined}
    foot={channel ? <Button variant="primary" type="submit" disabled={busy || !query.trim()}>Create channel</Button> : null}>
    <input type={channel ? 'text' : 'search'} autoFocus aria-label={label[picker]} placeholder={channel ? 'Channel name' : search ? 'Search team messages' : 'Find a conversation'} value={query} onChange={(e) => setQuery(e.target.value)} />
    {error && <p role="alert">{error}</p>}
    {search && <Results rooms={rooms} search={query} />}
    {!search && !channel && rooms.map((room) => <Destinations key={room.view.room} room={room} compose={picker === 'compose'} query={query} />)}
  </Dialog>;
}
