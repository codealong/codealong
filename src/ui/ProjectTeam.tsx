// A project has one team. Keep the controller in the main window, above its project
// switcher and session header, so pinned cards and other windows never start polling.
import { createContext, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { teamChange } from '../api';
import { botsIn } from '../bots';
import { addToDraft } from '../drafts';
import { isTeammateKey, teamKeyOf } from '../teammates';
import type { SessionTopic } from '../sessionComments';
import type { Placed } from '../lanes';
import type { BotItem, Lane, Session, ProjectSummary } from '../types';
import { ProjectIcon, ProjectIcons, ProjectShown, projectIconMap } from './ProjectSaid';
import { useLatest } from '../latest';
import { clearNotice, failedNotice, reportNotice } from '../notices';
import { ALL_PROJECTS } from '../quick';
import type { TeamChange, TeamTopic, TeamView } from '../types';
import { canPost, groupOpen, mine, online, person, personId, pending, sessionKeyOf, sideChats, teamRowLit, topicKey, unreadFor, workOf, type TeamList, type InboxFilter, type OpenTeam } from '../team';
import { Whose } from './ListBar';
import { Button, Dialog, Icon, NavItem, Row } from './primitives';
import { JoinTeam, TeamMembers } from './TeamMembers';
import { TeamContent, TeamPicker, type Picker } from './TeamInbox';
import { useTeamFeeds, type Place } from '../useTeamFeeds';
import { readStored, strings, writeStored } from '../stored';
import { useTeamMentions } from './TeamMentions';
import { isBotPage, leaveBotPage, useBotDialog } from '../botDialog';
import { teamBots } from '../teamMentions';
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
  /** Shows a session in Sessions, with what the team says about it in its conversation: one of
   *  yours by its key here, a teammate's by the key it's listed by (teammates.ts). */
  showSession: (key: string) => void;
  /** A message asked for from outside Team (a bot's post, BotTeammates.tsx), to start once its
   *  team is read. */
  ask: TeamAsk | null;
  asked: () => void;
  report: (message: string) => void;
}

/** A message to whose session `key` (teammates.ts) names, in the project their team is in, with
 *  the words to start it with. */
export interface TeamAsk { key: string; project: string; text: string }

export type Change = (action: TeamChange) => Promise<string | null | false>;
type Tab = 'members' | 'sharing' | 'computers';
interface Context {
  all: boolean;
  rooms: RoomProps[];
  current?: RoomProps;
  /** Team's page shows: only then is a channel or person in the sidebar lit. */
  shown: boolean;
  list: TeamList;
  joined: number;
  show: () => void;
  personal: () => void;
  badge: number;
  page: ReactNode;
  browse: (list: TeamList) => void;
  /** Which projects' groups under All projects were opened or folded by hand, by room. */
  folds: ReadonlyMap<string, boolean>;
  fold: (room: string, open: boolean) => void;
  manage: (p: string, tab?: Tab) => void;
  pulls: () => void;
  setup: () => void;
  available: boolean;
}
const Team = createContext<Context | null>(null);

/** The team discussion a session's comments are in, where the main window shows the session
 *  (TeammateSession.tsx): a teammate's by the room and computer its key names, one of yours by the
 *  id your team knows it by while you share it. None in the other windows, which have no team, or
 *  for a session no team has. */
export function useSessionRoom(key: string, project: string): { room: RoomProps; topic: SessionTopic } | undefined {
  const ctx = useContext(Team);
  if (!ctx) return undefined;
  const shared = teamKeyOf(key);
  if (shared) {
    const room = ctx.rooms.find((r) => r.view.room === shared.room);
    return room && { room, topic: { kind: 'session', owner: shared.owner, id: shared.id } };
  }
  const room = ctx.rooms.find((r) => r.project === project);
  const local = room?.view.localKeys;
  const id = local && Object.keys(local).find((i) => local[i] === key);
  return room && id ? { room, topic: { kind: 'session', owner: room.view.me, id } } : undefined;
}

// Whose todos show, as every list's bar has at its end (ListBar.tsx `Whose`).
// Team todos use Team's own page, so personal Todo shortcuts and agent
// actions cannot operate on a hidden selection while editing shared work.
export function TodoScope({shared = false}: {shared?: boolean}) {
  const team = useContext(Team);
  if (!team || !(team.all ? team.joined : team.rooms.length)) return null;
  const switchTodos = (scope: string) => {
    if (scope === 'personal') team.personal();
    else { team.browse('todos'); team.show(); }
  };
  return <Whose className="ca-todo-scope" label="Whose todos">
    <button type="button" aria-pressed={!shared} title="Your own todos" onClick={() => switchTodos('personal')}>Mine</button>
    <button type="button" aria-pressed={shared} title="The todos your team shares" onClick={() => switchTodos('team')}>Team</button>
  </Whose>;
}

/** Team after PRs' own choices (All, Yours, Others; ListBar.tsx `Whose`): it opens the team's
 *  PRs. None outside a team. */
export function TeamPullsChoice() {
  const ctx = useContext(Team);
  if (!ctx || !(ctx.all ? ctx.joined : ctx.rooms.length)) return null;
  return <button type="button" aria-pressed={false} title="The team’s PRs, shared PRs among them" onClick={ctx.pulls}>Team</button>;
}

export function TeamSettingsButton({project}: {project: string}) {
  const ctx = useContext(Team);
  if (!ctx) return null;
  return <Button size="sm" variant="ghost" icon="users" onClick={() => ctx.manage(project)}>Team settings</Button>;
}

// What you write to your agent never goes to the team. Naming a teammate in it offers to post it
// as a comment on this session instead, which the team reads in its conversation; only that
// click posts, the text alone, and the box is cleared once it went.
export function usePromptMentions(project: string | undefined, session: string, text: string, edit: (body: string) => void) {
  const found = useSessionRoom(text.includes('@') ? session : '', project ?? '');
  const typed = useLatest(text);
  const v = found?.room.view;
  const usable = found && v && canPost(v, found.topic) ? found : undefined;
  const mentions = useTeamMentions(usable?.room.view, text, edit);
  const share = usable && mentions.ids.length > 0 && <Button size="sm" icon="message-circle" disabled={usable.room.busy}
    title="Post this as a comment on this session for your team, not to its agent: the people named are told."
    onClick={async () => {
      const sent = text;
      const post = {topic: usable.topic, action: 'discuss' as const, body: sent.trim(), mention: mentions.ids, link: null, reply: null, anchor: null};
      // What's typed while it posts stays: the box is cleared only of what went.
      if (await usable.room.change({kind: 'post', post}) !== false && typed.current === sent) edit('');
    }}>Comment for the team · {mentions.ids.map((id) => '@' + person(usable.room.view, id)).join(', ')}</Button>;
  return {...mentions, share};
}

export function ProjectTeam({ project, projects, bots, shown, show, personal, homeOf, onShow, onShowShared, onNew, report, ask, asked, children }: Omit<Props, 'draft' | 'showSession'> & {
  homeOf: (key: string) => Placed | undefined;
  onShow: (lane: Lane, session: Session) => void;
  /** Shows a teammate's session in Sessions, once it's read, by the key it's listed by. */
  onShowShared: (key: string) => void;
  onNew: (text: string, project: string) => void;
}) {
  const icons = useMemo(() => projectIconMap(projects), [projects]);
  const showSession = (key: string) => {
    if (isTeammateKey(key)) return onShowShared(key);
    const home = key ? homeOf(key) : undefined;
    if (!home) return report('This session is no longer available.');
    onShow(home.lane, home.session);
  };
  const draft = (source: string, key: string | null, text: string) => {
    if (!key) return onNew(text, source);
    const home = homeOf(key);
    if (!home) return report('This session is no longer available.');
    addToDraft(key, text);
    onShow(home.lane, home.session);
  };
  return <ProjectShown.Provider value={project}>
    <ProjectIcons.Provider value={icons}>
      <Controller shown={shown} show={show} personal={personal} projects={projects} project={project} draft={draft} showSession={showSession} bots={bots} ask={ask} asked={asked} report={report}>{children}</Controller>
    </ProjectIcons.Provider>
  </ProjectShown.Provider>;
}

interface Settings { project: string; tab: Tab }

/** Team's way to open what's asked for, but a session: what's said about one is in its own
 *  conversation in Sessions, so Team shows it there (`show`, by the key it's listed by), and has
 *  no page of its own for one. */
function sessionsElsewhere(view: TeamView, show: (key: string) => void, open: OpenTeam): OpenTeam {
  return (to, message, thread) => (typeof to !== 'string' && to.kind === 'session' ? show(sessionKeyOf(view, to)) : open(to, message, thread));
}

/** Starts the message asked for from outside Team once its team is read: the direct conversation
 *  with whose session it's about, its words in the box with the session linked, for you to change
 *  and send. The project may only just have been picked, so a team that isn't read yet isn't one
 *  that's gone, but one this window doesn't read (`reads`) isn't waited for. */
function useTeamAsk({ ask, asked, rooms, feeds, reads, drafts, report }: Pick<Props, 'ask' | 'asked' | 'report'> & { rooms: RoomProps[]; feeds: ReturnType<typeof useTeamFeeds>; reads: string[]; drafts: TeamDrafts }) {
  const at = ask && teamKeyOf(ask.key);
  const room = at ? rooms.find((r) => r.view.room === at.room && r.view.members.some((m) => m.id === at.owner)) : undefined;
  const never = !!ask && !feeds.loading && !reads.includes(ask.project);
  const read = (ask && feeds.feeds.get(ask.project)) ?? (never ? { error: feeds.index.error } : undefined);
  const latest = useLatest({ at, room, read, asked, report });
  const settled = !!room || !!read;
  useEffect(() => {
    const { at: to, room: r, read: got, asked: done, report: say } = latest.current;
    if (!ask || !to || !settled) return;
    done();
    if (!r) return say(got?.error ? `Couldn’t read ${ask.project}’s team: ${got.error}` : 'This person is no longer on a team here.');
    const topic: TeamTopic = { kind: 'direct', to: personId(r.view, to.owner) };
    drafts.start(r.view, topic, ask.text, { kind: 'session', owner: to.owner, id: to.id });
    r.open(topic);
  }, [ask, settled, drafts, latest]);
}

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

/** Which of Team's pages shows: Inbox, Threads, or the team's todos, which are Todo's (its
 *  Mine | Team choice). Leaving the team's todos, by any way out of Team, it's Inbox again. */
function useTeamPage(shown: boolean) {
  const [list, setList] = useState<TeamList>('inbox');
  useEffect(() => {
    if (!shown && list === 'todos') setList('inbox');
  }, [shown, list]);
  return [list, setList] as const;
}

/** The team whose conversation shows: on its own page, or beside Inbox or Threads (`Place.peek`), which
 *  leaves the list and the sidebar's Team row as they are. */
function showing(rooms: RoomProps[], chosen: Place | null | undefined, all: boolean): { beside?: RoomProps; current?: RoomProps } {
  if (chosen === null) return {};
  if (!chosen) return { current: all ? undefined : rooms[0] };
  const at = rooms.find((r) => r.view.room === chosen.room && r.project === chosen.project);
  return chosen.peek ? { beside: at } : { current: at };
}

function Controller({ project: scope, projects, children, bots, draft, shown, show, personal, showSession, ask, asked, report }: Props) {
  const all = scope === ALL_PROJECTS;
  const names = projects.map((p) => p.name).filter((n) => n && n !== ALL_PROJECTS && n !== 'Elsewhere');
  const [overlay, setOverlay] = useState<Overlay>();
  const [settings, setSettings] = useState<Settings>();
  const [pulls, setPulls] = useState(false);
  const [adding, setAdding] = useState(false);
  const [list, setList] = useTeamPage(shown);
  // undefined opens the default channel in a single project. null is an explicit return to the list.
  const [chosen, setPlace] = useState<Place | null>();
  const [filter, setFilter] = useState<InboxFilter>('All');
  const [mask, setMask] = useState('');
  const [saved, setSaved] = useState(new Map<string, string[]>());
  const [folds, setFolds] = useState<ReadonlyMap<string, boolean>>(new Map());
  const fold = useMemo(() => (room: string, open: boolean) => setFolds((m) => new Map(m).set(room, open)), []);
  const [drafts] = useState(() => new TeamDrafts());
  const scroll = useRef(0);
  // A bot's settings in its place cover it too: nothing under them is read.
  const botPage = isBotPage(useBotDialog());
  const covered = !!settings || !!overlay || adding || pulls || botPage;
  const readTeams = shown || pulls;
  const feeds = useTeamFeeds(scope, names, readTeams, chosen, settings?.project, covered);
  const selected = all ? feeds.joined : names.filter((p) => p === scope);
  const [errors, setErrors] = useState(new Map<string, string>());
  const clear = () => {
    setErrors((m) => m.size ? new Map() : m);
    setOverlay(undefined);
    setSettings(undefined);
    setPulls(false);
    setAdding(false);
  };
  useEffect(() => {
    clear();
    setPlace(undefined);
    setList('inbox');
    setMask('');
    setFilter('All');
    scroll.current = 0;
  }, [scope, setList]);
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
    leaveBotPage();
    feeds.stopTyping();
    setPlace(null);
    setList(next);
  }
  const error = (p: string) => [errors.get(p), feeds.feeds.get(p)?.error || feeds.feeds.get(p)?.view?.error].filter(Boolean).join(' · ');
  // The sidebar's New channel and New direct message are there whichever view shows: their dialog
  // is Team's, so Team comes with it.
  const pick = (picker: Picker, rooms: string[]) => {
    setOverlay({picker, rooms});
    if (!shown) show();
    leaveBotPage();
  };

  function roomFor(project: string, view: TeamView): RoomProps {
    const base = {project, room: view.room, to: {kind: 'channel', name: 'general'} as TeamTopic};
    const place = chosen?.room === view.room && chosen.project === project ? chosen : base;
    const open = sessionsElsewhere(view, (key) => {
      clear();
      feeds.stopTyping();
      showSession(key);
    }, (to, message, thread) => {
      if (to === 'members') return manage(project);
      if (typeof to === 'string') return browse(to);
      clear();
      feeds.stopTyping();
      if (!shown) show();
      setPlace({...base, to, message, thread});
      // From the sidebar, beside a bot's settings: Team shows in their place.
      leaveBotPage();
    });
    const key = 'codealong.team-saved.' + view.room;
    const bookmarks = saved.get(key) ?? readStored(key, strings, [] as string[]);
    return {
      view, project, change: actions.change(project, view.room), busy: actions.busy.has(project),
      open, place, pick: (picker) => pick(picker, [view.room]), drafts, covered,
      draft: (target, text) => draft(project, target, text),
      back: () => browse(list), settings: (tab) => manage(project, tab),
      peek: (row) => {
        clear();
        feeds.stopTyping();
        setPlace(row ? {project, room: view.room, to: row.topic, message: row.message, thread: row.thread, peek: row.key} : null);
      },
      saved: bookmarks, save: (id) => {
        const next = bookmarks.includes(id) ? bookmarks.filter((i) => i !== id) : [...bookmarks, id];
        writeStored(key, strings, next);
        setSaved((m) => new Map(m).set(key, next));
      },
      detail: (detail, sideReply) => { feeds.stopTyping(); setPlace({...place, detail, sideReply}); },
      bots: bots ?? [],
      botSessions: botsIn(bots, project).flatMap((b) => b.session && !b.id.startsWith('@') && !b.session.startsWith('@') ? [{key: b.session, name: b.name}] : []),
      onType: (topic) => feeds.onType(view.room, topic),
    };
  }

  const rooms = selected.flatMap((p) => {
    const v = feeds.feeds.get(p)?.view;
    return v && !v.waiting ? [roomFor(p, v)] : [];
  });
  const { beside, current } = showing(rooms, chosen, all);
  useTeamAsk({ ask, asked, rooms, feeds, reads: selected, drafts, report });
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
  const loading = feeds.loading;
  const problems = [feeds.index.error, ...selected.map((p) => error(p) && p + ' · ' + error(p))].filter(Boolean);
  const page = <TeamContent {...{all, rooms, current, beside, list, browse, filter, setFilter, mask, setMask, scroll, loading}} errors={problems}
    waiting={selected.filter((p) => feeds.feeds.get(p)?.view?.waiting)} manage={manage}
    setup={all ? null : setup(scope)} pick={pick} add={() => setAdding(true)} available={available.length > 0} />;
  const picked = rooms.filter((r) => overlay?.rooms.includes(r.view.room));
  return <Team.Provider value={{all, rooms, current, shown, list, badge, page, browse, folds, fold, manage,
    joined: selected.length, show, personal, pulls: () => setPulls(true),
    available: available.length > 0, setup: () => setAdding(true)}}>
    {children}
    {pulls && <TeamPulls rooms={rooms} loading={loading} error={problems.join(' · ')} close={clear} />}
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
  /** Your bots, for showing your copy of one the team shares. */
  bots: readonly BotItem[];
  botSessions: {key: string; name: string}[];
  onType: (topic: TeamTopic) => void;
  place: Place;
  detail: (to?: Place['detail'], sideReply?: string) => void;
  /** Shows a conversation beside Inbox or Threads, by its row; none puts it away. */
  peek: (row?: {key: string; topic: TeamTopic; message: string; thread: boolean}) => void;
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

/** Whether Team shows the team's todos, which are Todo's (its Mine | Team choice): the sidebar
 *  lights Todo for them, not Team. */
export function useTeamTodosShown() {
  const ctx = useContext(Team);
  return !!ctx && ctx.list === 'todos' && !ctx.current;
}

/** Goes to Team's own page, its tabs, for the Team row pressed while Team shows: from a channel or
 *  a person, the tab you were on; from the team's todos, which are Todo's, Inbox. */
export function useTeamOverview() {
  const ctx = useContext(Team);
  return () => ctx?.browse(ctx.list === 'todos' ? 'inbox' : ctx.list);
}

/** Whether TeamNav lights one of its rows, so the sidebar leaves the Team row itself unlit. */
export function useTeamRowLit() {
  const ctx = useContext(Team);
  if (!ctx || !ctx.shown || !ctx.all && !ctx.rooms.length) return false;
  const c = ctx.current;
  return teamRowLit(c, !ctx.all || !c || groupOpen(ctx.folds, c.view.room, ctx.rooms[0] === c, true));
}

/** The people in the collapsed sidebar, under Team: each person's face with their presence and
 *  what they sent you unread, lit while their direct messages show. A channel's unread counts on
 *  Team's own badge. */
export function useTeamFaces() {
  const ctx = useContext(Team);
  if (!ctx) return [];
  const { rooms, all, current, shown } = ctx;
  return rooms.flatMap((room) => sideChats(room.view).direct.map(({ topic, name, id }) => ({
    key: room.view.room + ':' + id,
    label: all ? `${name} · ${room.project}` : name,
    face: <Face view={room.view} id={id} presence />,
    unread: unreadFor(room.view)(topic),
    lit: shown && current === room && topicKey(room.place.to) === topicKey(topic),
    open: () => room.open(topic),
  })));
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

/** A bot's face in a team's conversation, where it answered: its emoji while it's offered, else a
 *  robot. */
export function BotMark({view, id, emoji: shared}: {view: TeamView; id: string; emoji?: string}) {
  const emoji = shared || teamBots(view).find((b) => b.id === id)?.emoji;
  return <span className="ca-team-face is-bot" title="A bot">{emoji || <Icon name="robot" size={16} />}</span>;
}

/** A team's project: its picture, or its first letter, and its name, which `bare` leaves to the tooltip. */
export function ProjectTag({project, bare = false}: {project: string; bare?: boolean}) {
  const icons = useContext(ProjectIcons);
  return <span className="ca-team-project" title={project}>
    <ProjectIcon src={icons.get(project)} size={16} fallback={<span aria-hidden="true">{Array.from(project)[0]?.toUpperCase()}</span>} />
    {!bare && <strong>{project}</strong>}
  </span>;
}

/** Team's channels and people in the sidebar, whatever view shows: under All projects, each team's
 *  in a group that folds. Team's own pages, Inbox and Threads, are tabs on its page. */
export function TeamNav() {
  const ctx = useContext(Team);
  // A bot's settings in Team's place light the bot, not a row here.
  const page = isBotPage(useBotDialog());
  if (!ctx || !ctx.all && !ctx.rooms.length) return null;
  const { rooms, all, current, shown, folds, fold } = ctx;
  return <>
    {all && <div className="ca-label ca-side-label ca-team-label">Project teams
      {ctx.available && <Button variant="ghost" size="sm" icon="plus" title="Start or join a team" aria-label="Start or join a team" onClick={ctx.setup} />}
    </div>}
    {rooms.map((r, i) => <TeamGroup key={r.view.room} room={r} all={all} active={shown && !page && current === r} first={i === 0} folds={folds} fold={fold} />)}
  </>;
}

function TeamGroup({room, active, all, first, folds, fold}: {room: RoomProps; active: boolean; all: boolean; first: boolean;
  folds: ReadonlyMap<string, boolean>; fold: (room: string, open: boolean) => void}) {
  const {view: v, project, open, pick, settings} = room;
  const expanded = groupOpen(folds, v.room, first, active);
  const expand = (open: boolean) => fold(v.room, open);
  const key = active ? topicKey(room.place.to) : '';
  useEffect(() => { if (key) fold(v.room, true); }, [key, fold, v.room]);
  const count = unreadFor(v);
  const chats = sideChats(v);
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
      {chats.channels.map(({topic, name}) => nav(topic, name, <span aria-hidden="true">#</span>))}
      {!all && <div className="ca-label ca-side-label ca-team-label">Direct messages
        <Button size="sm" variant="ghost" icon="plus" title="New direct message" aria-label={'New direct message in ' + project} onClick={() => pick('direct')} />
      </div>}
      {chats.direct.map(({topic, name, id}) => nav(topic, name, <Face view={v} id={id} presence />))}
    </>}
  </>;
}

// Some shared PRs have no corresponding session or local checkout.
function TeamPulls({rooms, loading, error, close}: {rooms: RoomProps[]; loading: boolean; error: string; close: () => void}) {
  const [query, setQuery] = useState('');
  const groups = rooms.flatMap(({project, view, open}) => {
    const match = project.toLowerCase().includes(query.trim().toLowerCase());
    const {pulls} = workOf(view, '', match ? '' : query);
    return pulls.size ? [<section key={view.room}>
      <ProjectTag project={project} />
      {Array.from(pulls, ([key, {repo, pr, owners}]) =>
        <Row key={key} className="ca-team-row">
          <Button size="sm" variant="ghost" onClick={() => open({kind: 'pull', repo, number: pr.number})}>
            {repo} #{pr.number} · {pr.state}</Button>
          <span>{pr.passed} passed · {pr.failed} failed · {pr.pending} pending</span>
          {owners.map((o) => person(view, o) + (online(view, o) ? '' : ' · Offline')).join(', ')}
        </Row>)}
    </section>] : [];
  });
  return <Dialog lifted foot={null} title="Team PRs" onClose={close} className="ca-team ca-team-picker">
    <input autoFocus type="search" aria-label="Find team PRs" placeholder="Find by project, repo, PR or person" value={query} onChange={(e) => setQuery(e.target.value)} />
    {error && <p role="alert">{error}</p>}
    {groups}
    {loading ? <p>Loading…</p> : !groups.length && <p>{query ? 'No matching PRs.' : 'No shared PRs yet.'}</p>}
  </Dialog>;
}
