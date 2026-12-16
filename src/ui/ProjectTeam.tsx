// A project has one team. Keep the controller in the main window, above its project
// switcher and session header, so pinned cards and other windows never start polling.
import { createContext, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { teamChange } from '../api';
import { botsIn } from '../bots';
import { addToDraft } from '../drafts';
import type { Placed } from '../lanes';
import type { BotItem, Lane, Session, ProjectSummary } from '../types';
import { ProjectIcon, ProjectIcons, ProjectShown, projectIconMap } from './ProjectSaid';
import { useLatest } from '../latest';
import { clearNotice, failedNotice, reportNotice } from '../notices';
import { ALL_PROJECTS } from '../quick';
import type { TeamChange, TeamTopic, TeamView } from '../types';
import { canPost, mine, online, people, person, personId, pending, topicKey, topicLabel, unreadFor, workOf, type TeamList, type InboxFilter, type OpenTeam } from '../team';
import { Button, Dialog, Icon, NavItem, Row, Seg, STATUS_WORD } from './primitives';
import { JoinTeam, TeamMembers } from './TeamMembers';
import { TeamContent, TeamPicker, type Picker } from './TeamInbox';
import { useTeamFeeds, type Place } from '../useTeamFeeds';
import { readStored, strings, writeStored } from '../stored';
import { useTeamMentions } from './TeamMentions';
import { TeamDrafts } from './TeamThread';

interface Props {
  project: string;
  projects: ProjectSummary[];
  bots?: readonly BotItem[];
  children: ReactNode;
  shown: boolean;
  show: () => void;
  personal: () => void;
  draft: (project: string, key: string | null, text: string) => void;
}

export type Change = (action: TeamChange) => Promise<string | null | false>;
type Tab = 'members' | 'sharing' | 'computers';
interface Context {
  all: boolean;
  rooms: RoomProps[];
  current?: RoomProps;
  list: TeamList;
  joined: number;
  show: () => void;
  personal: () => void;
  badge: number;
  page: ReactNode;
  openSession: (place: Place) => void;
  watch: (p?: string) => void;
  browse: (list: TeamList) => void;
  manage: (p: string, tab?: Tab) => void;
  setup: () => void;
  available: boolean;
}
const Team = createContext<Context | null>(null);

export function useOpenTeamSession() {
  return useContext(Team)?.openSession;
}

// Team todos use Team's own page, so personal Todo shortcuts and agent
// actions cannot operate on a hidden selection while editing shared work.
export function TodoScope({shared = false}: {shared?: boolean}) {
  const team = useContext(Team);
  if (!team || !(team.all ? team.joined : team.rooms.length)) return null;
  const switchTodos = (scope: string) => {
    if (scope === 'personal') team.personal();
    else { team.browse('todos'); team.show(); }
  };
  return <Seg className="ca-todo-scope" label="Todo list" options={[{id: 'personal', label: 'Personal'}, {id: 'team', label: 'Team'}]}
    value={shared ? 'team' : 'personal'} onPick={switchTodos} />;
}

export function TeamSettingsButton({project}: {project: string}) {
  const ctx = useContext(Team);
  if (!ctx) return null;
  return <Button size="sm" variant="ghost" icon="users" onClick={() => ctx.manage(project)}>Team settings</Button>;
}

// Agent send never posts to the team. Only an explicit click copies the
// text (no attachments) into a draft for this published session.
export function usePromptMentions(project: string | undefined, session: string, text: string, edit: (body: string) => void) {
  const room = useContext(Team)?.rooms.find((r) => r.project === project);
  const v = room?.view;
  const id = v && text.includes('@') && Object.keys(v.localKeys).find((id) => v.localKeys[id] === session);
  const topic = v && id ? {kind: 'session' as const, owner: v.me, id} : undefined;
  const mentions = useTeamMentions(v && topic && canPost(v, topic) ? v : undefined, text, edit);
  const share = room && v && topic && mentions.ids.length > 0 && <Button size="sm" icon="message-circle"
    title="Copy text into the team discussion for review. Send there to notify teammates."
    onClick={() => {
      room.drafts.appendPrompt(v.room, topic, text);
      room.open(topic);
    }}>Draft in team discussion · {mentions.ids.map((id) => '@' + person(v, id)).join(', ')}</Button>;
  return {...mentions, share};
}

export function TeamButton({ session, project }: { session: string; project: string }) {
  const ctx = useContext(Team);
  const watch = ctx?.all ? ctx.watch : undefined;
  useEffect(() => {
    watch?.(project);
    return () => watch?.();
  }, [watch, project]);
  const room = ctx?.rooms.find((r) => r.project === project);
  if (!room) return null;
  const v = room.view;
  const id = Object.keys(v.localKeys).find((id) => v.localKeys[id] === session);
  if (!id) return null;
  const topic: TeamTopic = { kind: 'session', id, owner: v.me };
  const count = unreadFor(v)(topic);
  return <Button size="sm" icon="message-circle" onClick={() => room.open(topic)}>Discussion{count ? ' · ' + count : ''}</Button>;
}

export function ProjectTeam({ project, projects, bots, shown, show, personal, homeOf, onShow, onNew, report, children }: Omit<Props, 'draft'> & {
  homeOf: (key: string) => Placed | undefined;
  onShow: (lane: Lane, session: Session) => void;
  onNew: (text: string, project: string) => void;
  report: (message: string) => void;
}) {
  const icons = useMemo(() => projectIconMap(projects), [projects]);
  const draft = (source: string, key: string | null, text: string) => {
    if (!key) return onNew(text, source);
    const home = homeOf(key);
    if (!home) return report('This session is no longer available.');
    addToDraft(key, text);
    onShow(home.lane, home.session);
  };
  return <ProjectShown.Provider value={project}>
    <ProjectIcons.Provider value={icons}>
      <Controller shown={shown} show={show} personal={personal} projects={projects} project={project} draft={draft} bots={bots}>{children}</Controller>
    </ProjectIcons.Provider>
  </ProjectShown.Provider>;
}

interface Settings { project: string; tab: Tab }
interface Overlay { picker: Picker; rooms: string[] }

function useActions(feeds: ReturnType<typeof useTeamFeeds>, manage: (project: string) => void, leave: (room: string) => void, error: (p: string, message: string) => void) {
  const [busy, setBusy] = useState(new Set<string>());
  const latest = useLatest(feeds);
  const change = (project: string, room: string | null): Change => async (action) => {
    const receipt = action.kind === 'seen';
    const start = action.kind === 'create' || action.kind === 'createReplicated' || action.kind === 'join';
    const notice = 'team-read-' + project;
    if (!receipt) {
      setBusy((s) => new Set(s).add(project));
      error(project, '');
    }
    try {
      const data = await teamChange(project, room, action);
      if (receipt || action.kind === 'leave') clearNotice(notice);
      if (start) manage(project);
      if (action.kind === 'leave' && room) leave(room);
      await latest.current.reload(project, start || action.kind === 'leave');
      return data;
    } catch (e) {
      if (receipt) reportNotice(failedNotice(notice, 'Team messages are still unread', 'Couldn’t mark them as read in ' + project, e));
      else error(project, String(e));
      return false;
    } finally {
      if (!receipt) setBusy((s) => { const next = new Set(s); next.delete(project); return next; });
    }
  };
  return { change, busy };
}

function Controller({ project: scope, projects, children, bots, draft, shown, show, personal }: Props) {
  const all = scope === ALL_PROJECTS;
  const names = projects.map((p) => p.name).filter((n) => n && n !== ALL_PROJECTS && n !== 'Elsewhere');
  const [overlay, setOverlay] = useState<Overlay>();
  const [settings, setSettings] = useState<Settings>();
  const [adding, setAdding] = useState(false);
  const [list, setList] = useState<TeamList>('inbox');
  // undefined opens the default channel in a single project. null is an explicit return to the list.
  const [chosen, setPlace] = useState<Place | null>();
  const [filter, setFilter] = useState<InboxFilter>('All');
  const [mask, setMask] = useState('');
  const [saved, setSaved] = useState(new Map<string, string[]>());
  const [drafts] = useState(() => new TeamDrafts());
  const scroll = useRef(0);
  const covered = !!settings || !!overlay || adding;
  const feeds = useTeamFeeds(scope, names, shown, chosen, settings?.project, covered);
  const selected = all ? feeds.joined : names.filter((p) => p === scope);
  const [errors, setErrors] = useState(new Map<string, string>());
  const clear = () => {
    setErrors((m) => m.size ? new Map() : m);
    setOverlay(undefined);
    setSettings(undefined);
    setAdding(false);
  };
  useEffect(() => {
    clear();
    setPlace(undefined);
    setList('inbox');
    setMask('');
    setFilter('All');
    scroll.current = 0;
  }, [scope]);
  function manage(project: string, tab: Tab = 'members') {
    clear();
    setSettings({project, tab});
  }
  const actions = useActions(feeds, manage, (room) => {
    drafts.forget(room);
    clear();
  }, (p, text) => setErrors((m) => new Map(m).set(p, text)));
  function browse(next: TeamList) {
    clear();
    feeds.stopTyping();
    setPlace(null);
    setList(next);
  }
  const error = (p: string) => [errors.get(p), feeds.feeds.get(p)?.error || feeds.feeds.get(p)?.view?.error].filter(Boolean).join(' · ');
  const pick = (picker: Picker, rooms: string[]) => setOverlay({picker, rooms});

  function roomFor(project: string, view: TeamView): RoomProps {
    const base = {project, room: view.room, to: {kind: 'channel', name: 'general'} as TeamTopic};
    const place = chosen?.room === view.room && chosen.project === project ? chosen : base;
    const open: OpenTeam = (to, message, thread) => {
      if (to === 'members') return manage(project);
      if (typeof to === 'string') return browse(to);
      clear();
      feeds.stopTyping();
      if (!shown) show();
      setPlace({...base, to, message, thread});
    };
    const key = 'codealong.team-saved.' + view.room;
    const bookmarks = saved.get(key) ?? readStored(key, strings, [] as string[]);
    return {
      view, project, change: actions.change(project, view.room), busy: actions.busy.has(project),
      open, place, pick: (picker) => pick(picker, [view.room]), drafts, covered,
      draft: (target, text) => draft(project, target, text),
      back: () => browse(list), settings: (tab) => manage(project, tab),
      saved: bookmarks, save: (id) => {
        const next = bookmarks.includes(id) ? bookmarks.filter((i) => i !== id) : [...bookmarks, id];
        writeStored(key, strings, next);
        setSaved((m) => new Map(m).set(key, next));
      },
      detail: (detail, sideReply) => { feeds.stopTyping(); setPlace({...place, detail, sideReply}); },
      botSessions: botsIn(bots, project).flatMap((b) => b.session && !b.id.startsWith('@') && !b.session.startsWith('@') ? [{key: b.session, name: b.name}] : []),
      onType: (topic) => feeds.onType(view.room, topic),
    };
  }

  const rooms = selected.flatMap((p) => {
    if (all && !shown && p !== feeds.session) return [];
    const v = feeds.feeds.get(p)?.view;
    return v && !v.waiting ? [roomFor(p, v)] : [];
  });
  const current = chosen ? rooms.find((r) => r.view.room === chosen.room && r.project === chosen.project)
    : chosen === undefined && !all ? rooms[0] : undefined;
  const available = feeds.index.counts ? names.filter((p) => !selected.includes(p)) : [];
  const badge = selected.reduce((n, p) => {
    const v = feeds.feeds.get(p)?.view;
    if (v && (!all || shown)) return n + v.unread.length + pending(v);
    return n + (feeds.index.counts?.get(p) ?? 0);
  }, 0);
  function setup(project: string, tab: Tab = 'members') {
    const entry = feeds.feeds.get(project);
    const view = entry?.view;
    const busy = actions.busy.has(project);
    const change = actions.change(project, view?.room ?? null);
    if (view) return <TeamMembers key={view.room} {...{view, project, busy, change, tab}} />;
    if (view === null) return <JoinTeam key={project} {...{project, busy, change}} />;
    return entry?.error ? null : <p>Loading…</p>;
  }
  const page = <TeamContent {...{all, rooms, current, list, filter, setFilter, mask, setMask, scroll}}
    loading={all && !feeds.index.error && (!feeds.index.counts || selected.some((p) => !feeds.feeds.has(p)))}
    errors={[feeds.index.error, ...selected.map((p) => error(p) && p + ' · ' + error(p))].filter(Boolean)}
    waiting={selected.filter((p) => feeds.feeds.get(p)?.view?.waiting)} manage={manage}
    setup={all ? null : setup(scope)} pick={pick} add={() => setAdding(true)} available={available.length > 0} />;
  const picked = rooms.filter((r) => overlay?.rooms.includes(r.view.room));
  return <Team.Provider value={{all, rooms, current, list, badge, page, watch: feeds.watchSession, browse, manage,
    joined: selected.length, show, personal,
    openSession: (place) => { clear(); feeds.stopTyping(); setPlace(place); show(); },
    available: available.length > 0, setup: () => setAdding(true)}}>
    {children}
    {shown && overlay && picked.length > 0 && <TeamPicker {...overlay} rooms={picked} error={error(picked[0].project)} close={clear} />}
    {adding && <Dialog lifted foot={null} title="Start or join a team" onClose={clear} className="ca-team ca-team-picker">
      <p>Choose a project.</p>
      {available.map((p) => <Button key={p} variant="ghost" onClick={() => manage(p)}>{p}</Button>)}
    </Dialog>}
    {settings && <Dialog lifted foot={null} title={settings.project + ' team'} onClose={clear} className="ca-team ca-team-settings" busy={actions.busy.has(settings.project)}>
      {error(settings.project) && <p role="alert">{error(settings.project)}</p>}
      {setup(settings.project, settings.tab)}
    </Dialog>}
  </Team.Provider>;
}

export interface RoomProps {
  view: TeamView;
  change: Change;
  busy: boolean;
  project: string;
  open: OpenTeam;
  draft: (key: string | null, text: string) => void;
  drafts: TeamDrafts;
  covered: boolean;
  botSessions: {key: string; name: string}[];
  onType: (topic: TeamTopic) => void;
  place: Place;
  detail: (to?: Place['detail'], sideReply?: string) => void;
  pick: (picker: Picker) => void;
  settings: (tab?: Tab) => void;
  back: () => void;
  saved: string[];
  save: (id: string) => void;
}

export function TeamPage() {
  return <main className="ca-board ca-team" aria-label="Team">{useContext(Team)?.page}</main>;
}

export function useTeamBadge() {
  return useContext(Team)?.badge ?? 0;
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

export function ProjectTag({project}: {project: string}) {
  const icons = useContext(ProjectIcons);
  return <span className="ca-team-project" title={project}>
    <ProjectIcon src={icons.get(project)} size={16} fallback={<span aria-hidden="true">{Array.from(project)[0]?.toUpperCase()}</span>} />
    <strong>{project}</strong>
  </span>;
}

export function TeamNav() {
  const ctx = useContext(Team);
  if (!ctx || !ctx.all && !ctx.rooms.length) return null;
  const { rooms, all, list, browse, current } = ctx;
  const item = (to: TeamList, label: string, icon: string) =>
    <NavItem className="ca-team-sub" label={label} active={!current && list === to} icon={icon} onClick={() => browse(to)} />;
  return <>
    {item('inbox', 'Inbox', 'inbox')}
    {item('threads', 'Threads', 'message')}
    {item('todos', 'Todos', 'list-check')}
    {item('planning', 'Planning', 'chart-bar')}
    {item('work', 'Shared work', 'stack')}
    {all && <div className="ca-label ca-side-label ca-team-label">Project teams
      {ctx.available && <Button variant="ghost" size="sm" icon="plus" title="Start or join a team" aria-label="Start or join a team" onClick={ctx.setup} />}
    </div>}
    {rooms.map((r, i) => <TeamGroup key={r.view.room} room={r} all={all} active={current === r} first={i === 0} />)}
  </>;
}

function TeamGroup({room, active, all, first}: {room: RoomProps; active: boolean; all: boolean; first: boolean}) {
  const {view: v, project, open, pick, settings} = room;
  const [expanded, expand] = useState(first || active);
  const key = active ? topicKey(room.place.to) : '';
  useEffect(() => { if (key) expand(true); }, [key]);
  const count = unreadFor(v);
  const addChannel = v.me === v.host && <Button size="sm" variant="ghost" icon="plus" title="New channel" aria-label={'New channel in ' + project} onClick={() => pick('channel')} />;
  const nav = (t: TeamTopic, label: string, lead: ReactNode) => <NavItem key={topicKey(t)} className="ca-team-chat" label={label}
    active={key === topicKey(t)} lead={lead} badge={count(t)} onClick={() => open(t)} />;
  return <>
    {all && <div className="ca-team-fold">
      <button type="button" aria-expanded={expanded} onClick={() => expand(!expanded)}>
        <Icon name={expanded ? 'chevron-down' : 'chevron-right'} size={13} /><ProjectTag project={project} />
        {!expanded && !!v.unread.length && <span className="ca-nav-badge">{v.unread.length}</span>}
      </button>
      {expanded && addChannel}
      {pending(v) > 0 && <Button size="sm" title="Pending requests" onClick={() => settings()}>{pending(v)}</Button>}
      <Button variant="ghost" size="sm" icon="dots" aria-label={project + ' team settings'} title="Team settings" onClick={() => settings()} />
    </div>}
    {(!all || expanded) && <>
      {!all && <div className="ca-label ca-side-label ca-team-label">Channels{addChannel}</div>}
      {v.channels.map((name) => nav({kind: 'channel', name}, name, <span aria-hidden="true">#</span>))}
      {!all && <div className="ca-label ca-side-label ca-team-label">Direct messages
        <Button size="sm" variant="ghost" icon="plus" title="New direct message" aria-label={'New direct message in ' + project} onClick={() => pick('direct')} />
      </div>}
      {people(v).filter((m) => !mine(v, m.id)).map((m) => nav({kind: 'direct', to: m.id}, m.name,
        <Face view={v} id={m.id} presence />))}
    </>}
  </>;
}

export function Work({view: v, open, settings, search}: Pick<RoomProps, 'view' | 'open' | 'settings'> & { search?: string }) {
  const [selection, setOwner] = useState('');
  const owner = search === undefined && v.members.some((m) => m.id === selection) ? personId(v, selection) : '';
  const [local, setQuery] = useState('');
  const query = search ?? local;
  const { repositories, pulls, tasks } = workOf(v, owner, query);
  const by = (id: string) => person(v, id) + (v.cached?.some((a) => a.member === id) ? ' · Offline' : '');
  const count = unreadFor(v);
  return <section className="ca-team-page">
    {search === undefined && <div className="ca-team-line">
      <select aria-label="Filter by member" value={owner} onChange={(e) => setOwner(e.target.value)}>
        <option value="">Everyone</option>
        {people(v).map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
      </select>
      <input type="search" placeholder="Find work" value={query} onChange={(e) => setQuery(e.target.value)} />
    </div>}
    {v.active.filter((a) => !mine(v, a.member) && a.presence.looking && a.presence.looking.kind !== 'direct').map((a) =>
      <div key={a.member} className="ca-team-line">{person(v, a.member)} is viewing {topicLabel(v, a.presence.looking!)}
        <Button size="sm" onClick={() => open(a.presence.looking!)}>Follow</Button></div>)}
    {!v.options.activity && <div className="ca-team-callout">Your activity is private. <Button size="sm" onClick={() => settings('sharing')}>Choose what to share</Button></div>}
    {!repositories.size && !tasks.length && <p>{query ? 'No matches.' : v.replicated ? 'No shared work yet.' : 'No work shared by online members yet.'}</p>}
    {Array.from(repositories, ([repo, rows]) => {
      const first = rows[0].owner;
      const sameOwner = rows.every((r) => r.owner === first);
      const author = (id: string) => <span className="ca-team-author"><Face view={v} id={id} />{by(id)}</span>;
      return <section key={repo} className="ca-team-repository">
        <header><Icon name="folder" size={16} /><h3>{repo}</h3>{sameOwner && author(first)}</header>
        {rows.map(({owner, tree: w}) => <div className="ca-team-branch" key={owner + ':' + w.id}>
          <div className="ca-team-branch-name"><Icon name="branch" size={14} />
            <span>{w.branch || 'Detached'}</span>{!sameOwner && author(owner)}
          </div>
          {!!w.sessions.length && <div>{w.sessions.map((s) => {
            const t: TeamTopic = { kind: 'session', owner, id: s.id };
            return <Row className="ca-team-row" key={s.id}>
              <Button variant="ghost" size="sm" icon="message-circle" onClick={() => open(t)}>{s.title || 'Session ' + s.id.slice(0, 6)}</Button>
              {count(t) > 0 && <strong>{count(t)} new</strong>}<span>{STATUS_WORD[s.status]}</span>
            </Row>;
          })}</div>}
        </div>)}
      </section>;
    })}
    {pulls.size > 0 && <h3>Pull requests</h3>}
    {Array.from(pulls, ([key, { repo, pr, owners }]) =>
      <Row key={key} className="ca-team-row"><Button size="sm" variant="ghost" onClick={() => open({ kind: 'pull', repo, number: pr.number })}>
        {repo} #{pr.number} · {pr.state}</Button><span>{pr.passed} passed · {pr.failed} failed · {pr.pending} pending</span>
        {owners.map((o) => person(v, o) + (online(v, o) ? '' : ' · Offline')).join(', ')}</Row>)}
    {tasks.length > 0 && <h3>Personal todos · Read only</h3>}
    {tasks.map(({ owner, task }) => <Row className="ca-team-row" key={owner + task.id}>
      {task.done ? 'Done' : 'Open'} · {task.title}<span>{by(owner)}</span></Row>)}
  </section>;
}
