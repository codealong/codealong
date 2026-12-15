// A project has one team. Keep the controller in the main window, above its project
// switcher and session header, so pinned cards and other windows never start polling.
import { createContext, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { teamChange, teamView } from '../api';
import { botsIn } from '../bots';
import { addToDraft } from '../drafts';
import type { Placed } from '../lanes';
import type { BotItem, Lane, Session, ProjectSummary } from '../types';
import { ProjectIcons, ProjectShown, projectIconMap } from './ProjectSaid';
import { useLatest } from '../latest';
import { clearNotice, failedNotice, reportNotice } from '../notices';
import { ALL_PROJECTS } from '../quick';
import type { TeamChange, TeamPresence, TeamTopic, TeamView } from '../types';
import { mine, online, people, person, personId, teamPresence, topicKey, topicLabel, unreadFor, workOf, type Destination, type OpenTeam } from '../team';
import { Button, NavItem, Row, STATUS_WORD } from './primitives';
import { JoinTeam, TeamMembers } from './TeamMembers';
import { TeamRoom, TeamPicker, type Picker } from './TeamRoom';

interface Props {
  project: string;
  bots?: readonly BotItem[];
  children: ReactNode;
  shown: boolean;
  show: () => void;
  draft: (key: string | null, text: string) => void;
}

export type Change = (action: TeamChange) => Promise<string | null | false>;
interface Context {
  room?: RoomProps;
  start?: ReactNode;
  error: string;
}
const Team = createContext<Context | null>(null);

export function TeamButton({ session }: { session: string }) {
  const ctx = useContext(Team)?.room;
  if (!ctx) return null;
  const v = ctx.view;
  const id = Object.keys(v.localKeys).find((id) => v.localKeys[id] === session);
  if (!id) return null;
  const topic: TeamTopic = { kind: 'session', id, owner: v.me };
  const count = unreadFor(v)(topic);
  return <Button size="sm" icon="message-circle" onClick={() => ctx.open(topic)}>Discussion{count ? ' · ' + count : ''}</Button>;
}

interface Place {
  project: string;
  to: Destination;
  message?: string;
  thread?: boolean;
  detail?: 'members' | TeamTopic;
  sideReply?: string;
}

export function ProjectTeam({ project, projects, bots, shown, show, homeOf, onShow, onNew, report, children }: Omit<Props, 'draft'> & {
  projects: ProjectSummary[];
  homeOf: (key: string) => Placed | undefined;
  onShow: (lane: Lane, session: Session) => void;
  onNew: (text: string) => void;
  report: (message: string) => void;
}) {
  const icons = useMemo(() => projectIconMap(projects), [projects]);
  const draft = (key: string | null, text: string) => {
    if (!key) return onNew(text);
    const home = homeOf(key);
    if (!home) return report('This session is no longer available.');
    addToDraft(key, text);
    onShow(home.lane, home.session);
  };
  return <ProjectShown.Provider value={project}>
    <ProjectIcons.Provider value={icons}>
      <Controller shown={shown} show={show} project={project} draft={draft} bots={bots}>{children}</Controller>
    </ProjectIcons.Provider>
  </ProjectShown.Provider>;
}

// Published work and presence have one subscription per project. Reading a team
// with no room configured is a local lookup and never starts the network service.
function useTeamFeed(project: string, enabled: boolean, place: Place | null) {
  const [result, setResult] = useState<{project: string; view: TeamView | null}>();
  const [error, setError] = useState('');
  const v = result?.project === project ? result.view : undefined;
  const shown = place?.project === project;
  const typing = useRef<{key: string; at: number} | null>(null);
  const generation = useRef(0);
  const refresh = useLatest(async () => {
    const gen = ++generation.current;
    const recent = typing.current && Date.now() - typing.current.at < 4000 ? typing.current.key : null;
    const presence: TeamPresence | null = shown && !document.hidden
      ? teamPresence(place.to, place.detail, recent) : null;
    try {
      const view = await teamView(project, presence);
      if (gen === generation.current) setResult({ project, view });
    } catch (e) {
      if (gen === generation.current) {
        setResult({ project, view: null });
        setError(String(e));
      }
    }
  });
  const hasTeam = !!v;
  useEffect(() => {
    if (!enabled) return;
    void refresh.current();
    const timer = setInterval(() => void refresh.current(), shown ? 2000 : hasTeam ? 6000 : 60000);
    return () => clearInterval(timer);
  }, [enabled, project, shown, hasTeam, refresh]);
  return { view: v, refresh, typing, error, setError };
}

function Controller({ project, children, bots, draft, shown, show }: Props) {
  const enabled = !!project && project !== ALL_PROJECTS && project !== 'Elsewhere';
  const [picker, pick] = useState<Picker>();
  const [saved, setPlace] = useState<Place | null>(null);
  const [busy, setBusy] = useState(false);
  const place: Place = saved?.project === project ? saved : { project, to: {kind: 'channel', name: 'general'} };
  const { view: v, refresh, typing, error, setError } = useTeamFeed(project, enabled, shown ? place : null);
  const current = useLatest(project);
  const open: OpenTeam = (to, message, thread) => {
    typing.current = null;
    setError('');
    pick(undefined);
    if (!shown) show();
    setPlace(to === 'members' ? {...place, detail: 'members'} : { project, to, message, thread });
  };
  const close = () => { setPlace(null); pick(undefined); };
  useEffect(() => {
    close();
    setError('');
  }, [project, setError]);

  const change: Change = async (action) => {
    // Receipt writes happen while the person is typing. They must never disable
    // the composer or clear a message error that the person is still looking at.
    const receipt = action.kind === 'seen';
    const notice = 'team-read-' + project;
    if (!receipt) {
      setBusy(true);
      setError('');
    }
    try {
      const data = await teamChange(project, v?.room ?? null, action);
      if (receipt || action.kind === 'leave') clearNotice(notice);
      if (current.current !== project) return false;
      if (action.kind === 'create' || action.kind === 'createReplicated' || action.kind === 'join') setPlace({project, to: {kind: 'channel', name: 'general'}, detail: 'members'});
      if (action.kind === 'leave') close();
      await refresh.current();
      return data;
    } catch (e) {
      if (receipt) reportNotice(failedNotice(notice, 'Team messages are still unread', 'Couldn’t mark them as read in ' + project, e));
      else if (current.current === project) setError(String(e));
      return false;
    } finally {
      if (!receipt) setBusy(false);
    }
  };
  const problem = error || v?.error || '';
  const room: RoomProps | undefined = v && !v.waiting ? {
    view: v, project, change, busy, open, place, draft, pick,
    detail: (detail, sideReply) => { typing.current = null; setPlace({...place, detail, sideReply}); },
    botSessions: botsIn(bots, project).flatMap((b) => b.session && !b.id.startsWith('@') && !b.session.startsWith('@') ? [{key: b.session, name: b.name}] : []),
    onType: (topic) => { typing.current = topic.kind === 'direct' ? null : { key: topicKey(topic), at: Date.now() }; },
  } : undefined;
  const start = v === undefined ? <p>Loading…</p> : !v ? <JoinTeam project={project} change={change} busy={busy} /> :
    v.waiting ? <TeamMembers view={v} project={project} change={change} busy={busy} /> : null;
  return <Team.Provider value={enabled ? { room, start, error: problem } : null}>
    {children}
    {shown && room && picker && <TeamPicker key={picker} {...room} picker={picker} error={problem} close={() => pick(undefined)} />}
  </Team.Provider>;
}

export interface RoomProps {
  view: TeamView;
  change: Change;
  busy: boolean;
  project: string;
  open: OpenTeam;
  draft: Props['draft'];
  botSessions: {key: string; name: string}[];
  onType: (topic: TeamTopic) => void;
  place: Place;
  detail: (to?: Place['detail'], sideReply?: string) => void;
  pick: (picker: Picker) => void;
}

export function TeamPage() {
  const state = useContext(Team);
  if (!state) return null;
  const { room, error, start } = state;
  return <main className="ca-board ca-team" aria-label="Team">
    {error && <div role="alert" className="ca-team-callout">{error}</div>}
    {room ? <TeamRoom {...room} key={room.view.room} /> : <div className="ca-team-setup">{start}</div>}
  </main>;
}

function pending(v: TeamView) {
  return v.pending.length + (v.identity?.requests.length ?? 0);
}

export function useTeamBadge() {
  const v = useContext(Team)?.room?.view;
  return v ? v.unread.length + pending(v) : 0;
}

export function Face({view, id, presence}: {view: TeamView; id: string; presence?: boolean}) {
  const owner = personId(view, id);
  const live = presence && online(view, owner);
  const name = person(view, owner);
  const tone = mine(view, owner) ? 'self' : ['purple', 'orange', 'blue'][owner.charCodeAt(0) % 3];
  return <span className={'ca-team-face is-' + tone} title={name + (presence ? live ? ' · Online' : ' · Offline' : '')}>
    {Array.from(name)[0]?.toUpperCase()}{presence && <i className={live ? 'is-online' : ''} />}
  </span>;
}

export function TeamNav() {
  const room = useContext(Team)?.room;
  if (!room) return null;
  const { view: v, place, open, pick } = room;
  const count = unreadFor(v);
  function nav(t: Destination, label: string, badge = 0, icon?: string, lead?: ReactNode) {
    const key = topicKey(t);
    const active = t === 'members' ? place.detail === t : key === topicKey(place.to);
    return <NavItem key={key} className={typeof t === 'string' ? 'ca-team-sub' : 'ca-team-chat'} label={label}
      active={active} icon={icon} lead={lead} badge={badge} onClick={() => open(t)} />;
  }
  return <>
    {nav('inbox', 'Inbox', v.unread.length, 'inbox')}
    {nav('threads', 'Threads', 0, 'message')}
    {nav('work', 'Shared work', 0, 'stack')}
    {nav('members', 'Members & sharing', pending(v), 'user-check')}
    <div className="ca-label ca-side-label ca-team-label">Channels
      {v.me === v.host && <Button size="sm" variant="ghost" icon="plus" title="New channel" aria-label="New channel" onClick={() => pick('channel')} />}
    </div>
    {v.channels.map((name) => nav({kind: 'channel', name}, name, count({kind: 'channel', name}), undefined, <span aria-hidden="true">#</span>))}
    <div className="ca-label ca-side-label ca-team-label">Direct messages
      <Button size="sm" variant="ghost" icon="plus" title="New direct message" aria-label="New direct message" onClick={() => pick('direct')} />
    </div>
    {people(v).filter((m) => !mine(v, m.id)).map((m) => nav({kind: 'direct', to: m.id}, m.name, count({kind: 'direct', to: m.id}), undefined,
      <Face view={v} id={m.id} presence />))}
  </>;
}

export function Work({view: v, open}: Pick<RoomProps, 'view' | 'open'>) {
  const [selection, setOwner] = useState('');
  const owner = v.members.some((m) => m.id === selection) ? personId(v, selection) : '';
  const [query, setQuery] = useState('');
  const { trees, pulls, tasks } = workOf(v, owner, query);
  const by = (id: string) => person(v, id) + (v.cached?.some((a) => a.member === id) ? ' · Offline' : '');
  const count = unreadFor(v);
  return <section className="ca-team-page">
    <div className="ca-team-line">
      <select aria-label="Filter by member" value={owner} onChange={(e) => setOwner(e.target.value)}>
        <option value="">Everyone</option>
        {people(v).map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
      </select>
      <input type="search" placeholder="Find work" value={query} onChange={(e) => setQuery(e.target.value)} />
    </div>
    {v.active.filter((a) => !mine(v, a.member) && a.presence.looking && a.presence.looking.kind !== 'direct').map((a) =>
      <div key={a.member} className="ca-team-line">{person(v, a.member)} is viewing {topicLabel(v, a.presence.looking!)}
        <Button size="sm" onClick={() => open(a.presence.looking!)}>Follow</Button></div>)}
    {!v.options.activity && <div className="ca-team-callout">Your activity is private. <Button size="sm" onClick={() => open('members')}>Choose what to share</Button></div>}
    {!trees.length && !tasks.length && <p>{query ? 'No matches.' : v.replicated ? 'No shared work yet.' : 'No work shared by online members yet.'}</p>}
    {trees.map(({ owner, tree: w }) => <div key={owner + w.id} className="ca-team-group">
      <div className="ca-team-line"><strong>{w.repo}</strong><span>{w.branch || 'Detached'}</span><strong className="ca-team-owner">{by(owner)}</strong></div>
      {w.sessions.map((s) => {
        const t: TeamTopic = { kind: 'session', owner, id: s.id };
        return <Row className="ca-team-row" key={s.id}>
          <Button variant="ghost" size="sm" icon="message-circle" onClick={() => open(t)}>{s.title || 'Session ' + s.id.slice(0, 6)}</Button>
          {count(t) > 0 && <strong>{count(t)} new</strong>}<span>{STATUS_WORD[s.status]}</span>
        </Row>;
      })}
    </div>)}
    {pulls.size > 0 && <h3>Pull requests</h3>}
    {Array.from(pulls, ([key, { repo, pr, owners }]) =>
      <Row key={key} className="ca-team-row"><Button size="sm" variant="ghost" onClick={() => open({ kind: 'pull', repo, number: pr.number })}>
        {repo} #{pr.number} · {pr.state}</Button><span>{pr.passed} passed · {pr.failed} failed · {pr.pending} pending</span>
        {owners.map((o) => person(v, o) + (online(v, o) ? '' : ' · Offline')).join(', ')}</Row>)}
    {tasks.length > 0 && <h3>Todos</h3>}
    {tasks.map(({ owner, task }) => <Row className="ca-team-row" key={owner + task.id}>
      {task.done ? 'Done' : 'Open'} · {task.title}<span>{by(owner)}</span></Row>)}
  </section>;
}
