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
import { locationOf, mine, online, people, person, personId, topicKey, topicLabel, unreadFor, workOf, type Destination, type OpenTeam } from '../team';
import { Button, Dialog, Row, STATUS_WORD } from './primitives';
import { JoinTeam, TeamMembers } from './TeamMembers';
import { TeamThread } from './TeamThread';

interface Props {
  project: string;
  bots?: readonly BotItem[];
  children: ReactNode;
  draft: (key: string | null, text: string) => void;
}

export type Change = (action: TeamChange) => Promise<string | null | false>;
interface Context {
  view: TeamView | null;
  open: OpenTeam;
}
const Team = createContext<Context | null>(null);

export function TeamButton({ session }: { session?: string }) {
  const ctx = useContext(Team);
  if (!ctx) return null;
  const { view: v, open } = ctx;
  if (session) {
    const id = v && Object.keys(v.localKeys).find((id) => v.localKeys[id] === session);
    if (!v || !id) return null;
    const topic: TeamTopic = { kind: 'session', id, owner: v.me };
    const count = unreadFor(v)(topic);
    return <Button size="sm" icon="message-circle" onClick={() => open(topic)}>Discussion{count ? ' · ' + count : ''}</Button>;
  }
  const pending = (v?.pending.length ?? 0) + (v?.identity?.requests.length ?? 0);
  const count = (v?.unread.length ?? 0) + pending;
  return <Button size="sm" variant="ghost" icon="users" className="ca-team-toggle" title="Project team" aria-label="Project team"
    onClick={() => open(pending ? 'members' : v?.unread.length ? 'inbox' : 'work')}>{count || undefined}</Button>;
}

interface Place {
  project: string;
  to: Destination;
  message?: string;
}

export function ProjectTeam({ project, projects, bots, homeOf, onShow, onNew, report, children }: Omit<Props, 'draft'> & {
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
      <Controller project={project} draft={draft} bots={bots}>{children}</Controller>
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
  const typing = useRef(0);
  const generation = useRef(0);
  const refresh = useLatest(async () => {
    const gen = ++generation.current;
    const topic = shown && typeof place.to !== 'string' && place.to.kind !== 'direct' ? place.to : null;
    const presence: TeamPresence | null = shown && !document.hidden
      ? { looking: topic, typing: !!topic && Date.now() - typing.current < 4000 } : null;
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

function Controller({ project, children, bots, draft }: Props) {
  const enabled = !!project && project !== ALL_PROJECTS && project !== 'Elsewhere';
  const [place, setPlace] = useState<Place | null>(null);
  const [busy, setBusy] = useState(false);
  const shown = place?.project === project;
  const { view: v, refresh, typing, error, setError } = useTeamFeed(project, enabled, place);
  const current = useLatest(project);
  const open: OpenTeam = (to, message) => {
    typing.current = 0;
    setError('');
    setPlace({ project, to, message });
  };
  const close = () => setPlace(null);
  useEffect(() => {
    setPlace(null);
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
      if (action.kind === 'create' || action.kind === 'createReplicated' || action.kind === 'join') open('members');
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
  const status = v?.waiting ? 'Waiting for approval' : v?.online ? 'Connected' : v?.replicated ? 'Offline · Saved here' : 'Offline · Messages will wait';
  return <Team.Provider value={enabled ? { view: v ?? null, open } : null}>
    {children}
    {enabled && shown && <Dialog lifted foot={null} title={project + ' · Team'} className="ca-team" onClose={close}
      aside={error || v?.error ? <span role="alert">{error || v?.error}</span> : v ? status : 'Your work stays private until you share it.'}>
      {v === undefined ? <div className="ca-team-page">Loading…</div> :
        !v ? <JoinTeam change={change} busy={busy} /> :
        v.waiting ? <TeamMembers view={v} project={project} change={change} busy={busy} /> :
        <Room key={v.room} view={v} project={project} change={change} busy={busy} open={open} place={place}
          botSessions={botsIn(bots, project).flatMap((b) => b.session && !b.id.startsWith('@') && !b.session.startsWith('@') ? [{key: b.session, name: b.name}] : [])}
          onType={() => { typing.current = Date.now(); }}
          draft={(key, text) => { close(); draft(key, text); }} />}
    </Dialog>}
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
  onType: () => void;
  place: Place;
}

function Room(props: RoomProps) {
  const { view: v, place: { to, message }, open, change } = props;
  const count = unreadFor(v);
  const [channel, setChannel] = useState('');
  function nav(t: Destination, label: string, n = 0, icon?: string) {
    const key = topicKey(t);
    return <Button key={key} size="sm" variant="ghost" aria-pressed={key === topicKey(to)} icon={icon}
      onClick={() => open(t)}>{label}{n ? ' · ' + n : ''}</Button>;
  }
  return <div className="ca-team-layout">
    <nav className="ca-team-rail" aria-label="Team">
      {nav('work', 'Project activity', 0, 'users')}
      {nav('inbox', 'Inbox', v.unread.length, 'inbox')}
      {nav('members', 'Members & sharing', v.pending.length + (v.identity?.requests.length ?? 0))}
      <h3>Channels</h3>
      {v.channels.map((name) => nav({ kind: 'channel', name }, '# ' + name, count({ kind: 'channel', name })))}
      {v.me === v.host && <form onSubmit={async (e) => {
        e.preventDefault();
        if (await change({ kind: 'channel', name: channel }) !== false) {
          open({ kind: 'channel', name: channel.trim().replace(/^#+/, '').toLowerCase() });
          setChannel('');
        }
      }}><input aria-label="New channel" placeholder="New channel" value={channel} onChange={(e) => setChannel(e.target.value)} />
        <Button type="submit" disabled={!channel.trim() || props.busy} size="sm" icon="plus" aria-label="Create channel" /></form>}
      <h3>Direct messages</h3>
      {people(v).filter((m) => !mine(v, m.id)).map((m) => nav({ kind: 'direct', to: m.id }, m.name,
        count({ kind: 'direct', to: m.id }), online(v, m.id) ? 'message-circle' : undefined))}
      {people(v).length < 2 && v.host === v.me && <Button size="sm" onClick={() => open('members')}>Invite someone</Button>}
    </nav>
    {to === 'work' ? <Work view={v} open={open} /> :
      to === 'members' ? <TeamMembers {...props} /> :
      to === 'inbox' ? <Inbox {...props} /> :
      <TeamThread key={topicKey(to)} {...props} topic={to} focus={message} />}
  </div>;
}

function Work({view: v, open}: Pick<RoomProps, 'view' | 'open'>) {
  const [selection, setOwner] = useState('');
  const owner = v.members.some((m) => m.id === selection) ? personId(v, selection) : '';
  const [query, setQuery] = useState('');
  const { trees, pulls, tasks } = workOf(v, owner, query);
  const by = (id: string) => person(v, id) + (v.cached?.some((a) => a.member === id) ? ' · Offline' : '');
  const count = unreadFor(v);
  return <section className="ca-team-page">
    <div className="ca-team-line"><h2>Project activity</h2>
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

function Inbox({view: v, open, change, busy}: RoomProps) {
  const [query, setQuery] = useState('');
  const [mentions, setMentions] = useState(false);
  const unread = new Set(v.unread);
  const rows = v.messages.filter((m) => (!mentions || m.post.mention.some((id) => mine(v, id))) &&
    (m.post.body + ' ' + person(v, m.author) + ' ' + topicLabel(v, locationOf(v, m))).toLowerCase().includes(query.toLowerCase()));
  return <section className="ca-team-page">
    <div className="ca-team-line"><h2>Inbox</h2>
      <Button size="sm" aria-pressed={mentions} onClick={() => setMentions(!mentions)}>Mentions</Button>
      <Button size="sm" disabled={busy || !unread.size} onClick={() => void change({kind: 'seen', ids: v.unread})}>Mark all read</Button>
    </div>
    <input type="search" placeholder="Search messages" value={query} onChange={(e) => setQuery(e.target.value)} />
    {!rows.length && <p>No messages here yet.</p>}
    {rows.reverse().map((m) => <Row key={m.id} className="ca-team-row">
      <Button size="sm" variant="ghost" onClick={() => open(locationOf(v, m), m.id)}>
        {unread.has(m.id) && '● '}{topicLabel(v, locationOf(v, m))} · {person(v, m.author)} · {m.post.body}
      </Button>
    </Row>)}
  </section>;
}
