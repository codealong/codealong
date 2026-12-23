// Merging happens only in the list. Every button keeps the source room's
// callbacks, even if the same person or channel appears in another project.
import { useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from 'react';
import { inboxRows, mine, pending, people, topicLabel, type InboxFilter, type TeamList } from '../team';
import type { TeamTopic } from '../types';
import { typed } from '../platform';
import { ListBar, ListTitle, ListTools, ViewMenu, viewSetting, Whose, type ListOption } from './ListBar';
import { Button, cx, Dialog, SectionHeader, Select } from './primitives';
import { TeamPane } from './TeamPane';
import { byDay, MessageRow, rowId, rowKey, type TeamRow } from './TeamRows';
import { TeamTodos } from './TeamTodos';
import { Face, ProjectTag, type RoomProps } from './ProjectTeam';
import { TeamRoom } from './TeamRoom';

export type Picker = 'channel' | 'direct' | 'compose' | 'search';
interface Overview {
  all: boolean;
  rooms: RoomProps[];
  /** The team whose conversation shows beside the list. */
  beside?: RoomProps;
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

/** Team's own pages, chosen at the start of the bar over them: the sidebar holds its channels and
 *  people. The team's todos are Todo's, by its Mine | Team choice. */
const TEAM_TABS = [
  { id: 'inbox' as const, label: 'Inbox', title: 'Each conversation at its latest message' },
  { id: 'threads' as const, label: 'Threads', title: 'Conversations with replies' },
];

const SHOWS: ListOption<InboxFilter>[] = [
  { id: 'All', label: 'All', icon: 'inbox', title: 'Every conversation' },
  { id: 'Mentions', label: 'Mentions', icon: 'at', title: 'Messages that mention you' },
  { id: 'Direct', label: 'Direct', icon: 'lock', title: 'Direct messages' },
  { id: 'Saved', label: 'Saved', icon: 'pin', title: 'Messages you saved' },
];

const toggled = (set: ReadonlySet<string>, key: string) => { const next = new Set(set); if (!next.delete(key)) next.add(key); return next; };

/** Inbox or Threads, and beside it the conversation of the row picked (TeamPane.tsx). */
function OverviewPage(props: Overview) {
  const {rooms, all, beside, list, filter, mask, setMask, scroll} = props;
  const visible = all && mask ? rooms.filter((r) => r.project === mask) : rooms;
  const threads = list === 'threads';
  const keep = beside?.place.peek;
  const listed = (of: InboxFilter) => visible.flatMap((room) => inboxRows(room.view, of, room.saved, threads, undefined, room === beside ? keep : undefined).map((r) => ({...r, room})))
    .sort((a, b) => b.m.at - a.m.at);
  const rows = listed(threads ? 'All' : filter);
  const waiting = (threads || filter === 'Unread' ? rows : listed('Unread')).filter((r) => r.fresh);
  const shown = beside && keep ? `${beside.view.room}:${keep}` : undefined;
  const viewport = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = viewport.current;
    if (!el) return;
    el.scrollTop = scroll.current;
    return () => { scroll.current = el.scrollTop; };
  }, [scroll]);
  const empty = !visible.length ? <>This team is unavailable. <Button size="sm" onClick={() => setMask('')}>Show all teams</Button></> :
    threads ? 'No threads yet.' : filter === 'Unread' ? 'You’re caught up.' : 'No messages here yet.';
  return <div className="ca-team-layout">
    <div className="ca-team-main">
      <OverviewBar {...props} visible={visible} threads={threads} unread={waiting.length} />
      <div className={cx('ca-board-body', 'ca-board-list', 'ca-team-inbox', threads && 'is-threads')} ref={viewport} role="tabpanel" id={`ca-teamtabs-${list}`} aria-labelledby={`ca-teamtabs-${list}-tab`}>
        {rows.length ? <Conversations rows={rows} shown={shown} threads={threads} away={beside && (() => beside.peek())} /> : <p className="ca-team-empty">{empty}</p>}
      </div>
    </div>
    {beside && <TeamPane key={beside.view.room} room={beside} others={waiting.filter((r) => rowKey(r) !== shown).length} next={nextUnread(rows, shown)} show={show} />}
  </div>;
}

/** The head of Inbox and Threads, as every list's: which of the two, all of it or what's unread, and
 *  how it shows and what it does. */
function OverviewBar({rooms, visible, all, threads, list, browse, filter, setFilter, mask, setMask, pick, unread}: Overview & {visible: RoomProps[]; threads: boolean; unread: number}) {
  const first = visible[0];
  const open = (kind: Picker) => pick(kind, visible.map((r) => r.view.room));
  const settings = [
    ...threads ? [] : [viewSetting('Show', SHOWS, filter === 'Unread' ? 'All' : filter, 'All', setFilter, (l) => l)],
    ...all ? [{label: 'Team', said: mask || null, control: <Select className="ca-team-filter" label="Filter by project" value={mask} onPick={setMask} options={[
      {id: '', label: 'All teams'}, ...!first ? [{id: mask, label: mask}] : [], ...rooms.map((r) => ({id: r.project, label: r.project})),
    ]} />}] : [],
  ];
  const readAll = () => {
    for (const r of visible) if (r.view.unread.length) void r.change({kind: 'seen', ids: r.view.unread});
  };
  return <ListBar>
    <ListTitle count={unread ? `${unread} unread` : undefined}>Team</ListTitle>
    <div className="ca-whose ca-team-tabs" role="tablist" aria-label="Team">
      {TEAM_TABS.map((t) => <button key={t.id} type="button" role="tab" id={`ca-teamtabs-${t.id}-tab`} aria-controls={`ca-teamtabs-${t.id}`} aria-selected={t.id === list} title={t.title} onClick={() => browse(t.id)}>{t.label}</button>)}
    </div>
    {!threads && <Whose label="Which messages">
      <button type="button" aria-pressed={filter === 'All'} onClick={() => setFilter('All')}>All</button>
      <button type="button" aria-pressed={filter === 'Unread'} onClick={() => setFilter('Unread')}>Unread{unread > 0 && ` ${unread}`}</button>
    </Whose>}
    <Button className="ca-team-search" size="sm" variant="ghost" icon="search" title="Search messages" aria-label="Search messages" disabled={!first} onClick={() => open('search')} />
    {!threads && unread > 0 && <Button size="sm" variant="ghost" icon="check" title="Mark all read" aria-label="Mark all read" onClick={readAll} />}
    {settings.length > 0 && <ListTools label="Team’s list"><ViewMenu label={threads ? 'How Threads shows' : 'How Inbox shows'} settings={settings} /></ListTools>}
    {visible.length === 1 && <Button size="sm" variant="ghost" icon="settings" title="Team settings" aria-label="Team settings" onClick={() => first.settings()}>{pending(first.view) || null}</Button>}
    <Button className="ca-listbar-add" size="sm" variant="ghost" icon="plus" aria-label="New message" title="New message" disabled={!first} onClick={() => open('compose')}>New message</Button>
  </ListBar>;
}

const show = (r: TeamRow) => r.room.peek({key: r.key, topic: r.topic, message: r.m.id, thread: r.thread});
const openRow = (r: TeamRow) => r.room.open(r.topic, r.m.id, r.thread);

/** The rows by day, and the list's own keys: the window's (mainKeys.ts) are for its other views' rows. */
function Conversations({rows, shown, threads, away}: {rows: TeamRow[]; shown?: string; threads: boolean; away?: () => void}) {
  const [folded, setFolded] = useState<ReadonlySet<string>>(new Set());
  const now = Date.now();
  const days = byDay(rows, now);
  const reached = days.filter((d) => !folded.has(d.label)).flatMap((d) => d.rows);
  const at = reached.findIndex((r) => rowKey(r) === shown);
  const step = (by: number) => {
    const to = reached[at < 0 ? 0 : Math.min(reached.length - 1, Math.max(0, at + by))];
    if (!to) return;
    show(to);
    document.getElementById(rowId(to))?.scrollIntoView({block: 'nearest'});
  };
  const keys: Record<string, (() => void) | undefined> = {
    ArrowDown: () => step(1), ArrowUp: () => step(-1), Enter: at >= 0 ? () => openRow(reached[at]) : undefined, Escape: away,
  };
  return <div className="ca-teamrows" role="listbox" aria-label={threads ? 'Threads' : 'Inbox'} tabIndex={0} aria-activedescendant={at >= 0 ? rowId(reached[at]) : undefined}
    onKeyDown={(e) => {
      const run = e.target === e.currentTarget && typed(e) && !e.shiftKey ? keys[e.key] : undefined;
      if (!run) return;
      e.preventDefault();
      e.stopPropagation();
      run();
    }}>
    {days.map((d) => <section key={d.label} className="ca-bayblock">
      <SectionHeader label={d.label} count={d.rows.length} folded={folded.has(d.label)} onToggle={() => setFolded((f) => toggled(f, d.label))} />
      {!folded.has(d.label) && d.rows.map((r) => <MessageRow key={rowKey(r)} row={r} now={now} threads={threads} selected={rowKey(r) === shown} onSelect={() => show(r)} onOpen={() => openRow(r)} />)}
    </section>)}
  </div>;
}

/** The next unread one down the list from the one shown, round to the top from the end. */
function nextUnread(rows: TeamRow[], shown: string | undefined): TeamRow | undefined {
  const at = rows.findIndex((r) => rowKey(r) === shown);
  return [...rows.slice(at + 1), ...rows.slice(0, Math.max(0, at))].find((r) => r.fresh);
}

const found = (rooms: RoomProps[], search: string): TeamRow[] =>
  rooms.flatMap((room) => inboxRows(room.view, 'All', room.saved, false, search).map((r) => ({...r, room}))).sort((a, b) => b.m.at - a.m.at);

const FOUND = 'ca-team-found';

/** What the search finds, the one Enter opens lit: the field keeps the keyboard. */
function Found({rows, at}: {rows: TeamRow[]; at: number}) {
  const now = Date.now();
  if (!rows.length) return <p className="ca-team-empty">No matching messages.</p>;
  return <div className="ca-teamrows" role="listbox" id={FOUND} aria-label="Messages found">{rows.map((r, i) => <MessageRow key={rowKey(r)} row={r} now={now} selected={i === at} onOpen={() => openRow(r)} />)}</div>;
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
  const [lit, setLit] = useState(0);
  const rows = search ? found(rooms, query) : [];
  const at = Math.min(lit, rows.length - 1);
  const onSearchKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (!typed(e) || e.shiftKey || e.nativeEvent.isComposing || at < 0) return;
    const by = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0;
    if (!by && e.key !== 'Enter') return;
    e.preventDefault();
    if (!by) return openRow(rows[at]);
    const next = Math.min(rows.length - 1, Math.max(0, at + by));
    setLit(next);
    document.getElementById(rowId(rows[next]))?.scrollIntoView({block: 'nearest'});
  };
  async function create() {
    if (!busy && query.trim() && await change({ kind: 'channel', name: query }) !== false)
      open({kind: 'channel', name: query.trim().replace(/^#+/, '').toLowerCase()});
  }
  return <Dialog lifted title={label[picker] + (rooms.length === 1 ? ' · ' + project : '')} onClose={close} className="ca-team ca-team-picker" onSubmit={channel ? create : undefined}
    foot={channel ? <Button variant="primary" type="submit" disabled={busy || !query.trim()}>Create channel</Button> : null}>
    <input type={channel ? 'text' : 'search'} autoFocus aria-label={label[picker]} placeholder={channel ? 'Channel name' : search ? 'Search team messages' : 'Find a conversation'} value={query}
      {...search && {role: 'combobox', 'aria-expanded': rows.length > 0, 'aria-controls': FOUND, 'aria-activedescendant': at >= 0 ? rowId(rows[at]) : undefined, onKeyDown: onSearchKey}}
      onChange={(e) => { setQuery(e.target.value); setLit(0); }} />
    {error && <p role="alert">{error}</p>}
    {search && <Found rows={rows} at={at} />}
    {!search && !channel && rooms.map((room) => <Destinations key={room.view.room} room={room} compose={picker === 'compose'} query={query} />)}
  </Dialog>;
}
