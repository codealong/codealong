// The project has one list of work. Only a repo's PR number identifies the same thing
// across machines. Session and checkout IDs are meaningful only alongside their publisher.
import { teammateKey } from './teammates';
import { ME } from './whose';
import type { ProjectFeed, SharedPull, TeamMessage, TeamTopic, TeamView } from './types';

export type Destination = TeamList | 'members' | TeamTopic;
export type OpenTeam = (to: Destination, message?: string, thread?: boolean) => void;

// Only presentation follows identity links. Session topics and every local action
// keep the original computer id, even on two computers with the same session id.
export function personId(v: TeamView, device: string) {
  return v.identity?.owners[device] ?? v.identity?.previous?.[device] ?? device;
}

export function people(v: TeamView) {
  return v.members.filter((m) => personId(v, m.id) === m.id);
}

export function computers(v: TeamView, owner: string) {
  return v.members.filter((m) => personId(v, m.id) === owner);
}

// A group DM commits to exactly the set of admissions shown when
// composing it. A change forces the sender to choose again.
export function audience(v: TeamView, to: string) {
  const devices = computers(v, to);
  if (devices.length < 2 || devices.some((d) => !v.identity?.admissions?.[d.id])) return '';
  return JSON.stringify(Object.fromEntries(devices.map((d) => [d.id, v.identity!.admissions![d.id]])));
}

// This join stays on this computer. A verified project endpoint already
// present in both local rosters can connect two different project aliases.
// No identity is ever inferred from a name, even when two labels match.
/** Whom a team todo can be assigned to, across the teams shown: one choice a person, however
 *  many of their computers are linked, for the team todos' assignee filter and picker. */
export function assigneeChoices(rooms: {view: TeamView; project: string}[]) {
  // A different linked computer can be the first member in each room.
  // Connect verified endpoints only within an authenticated person, then
  // use the same representative across the local set of rooms.
  const representative = new Map<string, string>();
  for (const {view} of rooms) {
    for (const m of people(view)) {
      const alias = view.identity?.verified?.[m.id];
      if (!alias) continue;
      const verified = computers(view, m.id).filter((d) => view.identity?.verified?.[d.id] === alias).map((d) => d.id);
      if (verified.length < 2) continue;
      const keys = new Set(verified.map((id) => representative.get(id) ?? id));
      const first = [...keys].sort()[0];
      for (const [id, key] of representative) if (keys.has(key)) representative.set(id, first);
      for (const id of verified) representative.set(id, first);
    }
  }
  // Another room can have a stale link. Never let it collapse two
  // current choices within one project into a single assignment token.
  const conflicts = new Set<string>();
  for (const {view} of rooms) {
    const seen = new Set<string>();
    for (const m of people(view)) {
      const key = representative.get(m.id);
      if (key && seen.has(key)) conflicts.add(key);
      if (key) seen.add(key);
    }
  }
  for (const [id, key] of representative) if (conflicts.has(key)) representative.delete(id);
  const options = new Map<string, {label: string; projects: string[]; assignees: Map<string, string>}>();
  for (const {view: v, project} of rooms) {
    for (const member of people(v)) {
      const token = v.todoPeople?.[member.id];
      if (!token) continue;
      const own = mine(v, member.id);
      const key = own ? 'me' : v.identity?.verified?.[member.id] ? representative.get(member.id) ?? member.id : JSON.stringify([v.room, token]);
      const group = options.get(key) ?? {label: own ? ME : member.name, projects: [] as string[], assignees: new Map<string, string>()};
      group.projects.push(project);
      group.assignees.set(v.room, token);
      options.set(key, group);
    }
  }
  return options;
}

export function mine(v: TeamView, id: string) {
  return personId(v, id) === personId(v, v.me);
}

export function online(v: TeamView, owner: string) {
  return v.active.some((a) => personId(v, a.member) === owner);
}

export function contact(view: TeamView, m: TeamMessage) {
  const t = m.post.topic;
  if (t.kind === 'direct') return m.author === view.me ? t.to : m.author;
}

export function locationOf(view: TeamView, m: TeamMessage): TeamTopic {
  const device = contact(view, m);
  return device ? { kind: 'direct', to: personId(view, device) } : m.post.topic;
}

export function topicKey(t: Destination) {
  if (typeof t === 'string') return t;
  switch (t.kind) {
    case 'channel': return JSON.stringify([t.kind, t.name]);
    case 'direct': return JSON.stringify([t.kind, t.to]);
    case 'session': return JSON.stringify([t.kind, t.owner, t.id]);
    case 'pull': return JSON.stringify([t.kind, t.repo, t.number]);
  }
}

// A window can have two composers. Only the public topic being viewed
// can carry typing presence, and only for its own composer.
export function teamPresence(to: Destination, detail: 'members' | TeamTopic | undefined, typing: string | null) {
  const topic = detail && detail !== 'members' ? detail : to;
  const looking = typeof topic !== 'string' && topic.kind !== 'direct' ? topic : null;
  return { looking, typing: !!looking && topicKey(looking) === typing };
}

/** What a member's computer shares, for Members: what it says it chose (`shares`, none from a
 *  Codealong that doesn't say), and how many sessions and dashboards that comes to. A computer
 *  that's offline has them as it last shared them. */
export function sharing(v: TeamView, device: string) {
  const active = v.active.find((a) => a.member === device);
  const from = active ?? v.cached?.find((a) => a.member === device);
  // One that worked in two worktrees is in both.
  const sessions = new Set(from?.feed.worktrees.flatMap((w) => w.sessions.map((s) => s.id))).size;
  return { online: !!active, choices: from?.presence.shares, sessions, dashboards: from?.presence.dashboards?.length ?? 0 };
}

export function person(v: TeamView, id: string) {
  return v.members.find((m) => m.id === personId(v, id))?.name ?? v.identity?.former?.[id] ?? 'Former member';
}

export function sessionOf(v: TeamView, t: Extract<TeamTopic, {kind: 'session'}>) {
  const member = v.active.find((a) => a.member === t.owner) ?? v.cached?.find((a) => a.member === t.owner);
  for (const w of member?.feed.worktrees ?? []) {
    const session = w.sessions.find((s) => s.id === t.id);
    if (session) return session;
  }
  return null;
}

export function topicLabel(v: TeamView, t: TeamTopic) {
  switch (t.kind) {
    case 'channel': return '#' + t.name;
    case 'direct': return person(v, t.to);
    case 'session': return person(v, t.owner) + ' · ' + (sessionOf(v, t)?.title || 'Session ' + t.id.slice(0, 6));
    case 'pull': return t.repo + ' #' + t.number;
  }
}

/** The key a session a team discusses is listed by here: one of yours by its own key, while you
 *  share it (none once you don't), a teammate's by the key their team lists it by (teammates.ts). */
export function sessionKeyOf(v: TeamView, t: Extract<TeamTopic, {kind: 'session'}>): string {
  return t.owner === v.me ? v.localKeys[t.id] ?? '' : teammateKey(v.room, t.owner, t.id);
}

/** Whether you can write in a conversation. In none about a PR, which is discussed on
 *  GitHub (the engine shows none, sharing/team.rs `unshown`). */
export function canPost(view: TeamView, topic: TeamTopic) {
  if (topic.kind === 'pull') return false;
  if (topic.kind === 'direct') return people(view).some((m) => m.id === topic.to && !mine(view, m.id));
  if (topic.kind === 'channel') return view.channels.includes(topic.name);
  return !!view.members.find((m) => m.id === view.me)?.comment &&
    (topic.kind !== 'session' || view.members.some((m) => m.id === topic.owner));
}

export function workOf(v: TeamView, member = '', query = '') {
  const trees: { owner: string; tree: ProjectFeed['worktrees'][number] }[] = [];
  const pulls = new Map<string, { repo: string; pr: SharedPull; owners: string[] }>();
  const matches = (s: string) => s.toLowerCase().includes(query.trim().toLowerCase());
  for (const { member: owner, feed } of [...v.active, ...(v.cached ?? [])]) {
    const who = personId(v, owner);
    if (member && who !== member) continue;
    for (const w of feed.worktrees) {
      const all = matches([person(v, owner), w.repo, w.branch, w.pr ? '#' + w.pr.number : ''].join(' '));
      const sessions = all ? w.sessions : w.sessions.filter((s) => matches(s.title ?? ''));
      if (!all && !sessions.length) continue;
      trees.push({ owner, tree: { ...w, sessions } });
      if (w.pr) {
        const key = topicKey({ kind: 'pull', repo: w.repo, number: w.pr.number });
        const p = pulls.get(key) ?? { repo: w.repo, pr: w.pr, owners: [] as string[] };
        if (!p.owners.includes(who)) p.owners.push(who);
        pulls.set(key, p);
      }
    }
  }
  trees.sort((a, b) => a.tree.repo.localeCompare(b.tree.repo) || (a.tree.branch ?? '').localeCompare(b.tree.branch ?? ''));
  // Keep separate devices' worktrees even when they have the same branch or session ids.
  const repositories = new Map<string, typeof trees>();
  for (const row of trees) {
    const name = row.tree.repo;
    if (!repositories.has(name)) repositories.set(name, []);
    repositories.get(name)!.push(row);
  }
  return { trees, repositories, pulls };
}

export function messagesFor(v: TeamView, t: TeamTopic) {
  const key = topicKey(t);
  return v.messages.filter((m) => topicKey(locationOf(v, m)) === key);
}

export function unreadFor(v: TeamView) {
  const ids = new Set(v.unread);
  const counts = new Map<string, number>();
  for (const m of v.messages) {
    if (!ids.has(m.id)) continue;
    const k = topicKey(locationOf(v, m));
    counts.set(k, (counts.get(k) ?? 0) + 1);
  }
  return (t: TeamTopic) => counts.get(topicKey(t)) ?? 0;
}

// A draft is always a local, editable suggestion. Never invoke send or paste in a terminal.
export function draftFrom(v: TeamView, messages: TeamMessage[]) {
  return messages.map((m) => 'Feedback from ' + person(v, m.author) + ' on ' + topicLabel(v, locationOf(v, m)) +
    '\n' + m.post.body.split('\n').map((line) => '> ' + line).join('\n')).join('\n\n');
}

export const reactions = ['👍', '❤️', '🎉', '👀', '✅', '🙌'];

export interface Discussion {
  root: TeamMessage;
  replies: TeamMessage[];
  reactions: Map<string, Map<string, string[]>>;
  latest: number;
  resolved: boolean;
}

// Older versions can read a reaction as an ordinary emoji reply. Never hide a
// link, mention or comment on a turn inside a chip. Replies needn't arrive in order.
export function threadsOf(v: TeamView) {
  const messages = new Map(v.messages.map((m) => [m.id, m]));
  const byId = new Map<string, Discussion>();
  const discussions: Discussion[] = [];
  function thread(m: TeamMessage) {
    const path = new Set<string>();
    let root = m;
    while (!byId.has(root.id) && root.post.reply) {
      const parent = messages.get(root.post.reply);
      if (!parent || path.has(parent.id) || !sameConversation(v, parent, m)) break;
      path.add(root.id);
      root = parent;
    }
    let group = byId.get(root.id);
    if (!group) {
      group = { root, replies: [], reactions: new Map(), latest: root.at, resolved: false };
      discussions.push(group);
      byId.set(root.id, group);
    }
    for (const id of path) byId.set(id, group);
    return group;
  }
  const parents = new Set(v.messages.map((m) => m.post.reply));
  for (const m of v.messages) {
    const group = thread(m);
    if (group.root === m) continue;
    const p = m.post;
    group.latest = Math.max(group.latest, m.at);
    if (p.action === 'resolve') group.resolved = true;
    if (!p.reply || parents.has(m.id) || p.action !== 'discuss' || p.link || p.anchor || p.mention.length || !reactions.includes(p.body)) {
      group.replies.push(m);
      continue;
    }
    const chips = group.reactions.get(p.reply) ?? new Map<string, string[]>();
    const authors = chips.get(p.body) ?? [];
    const who = personId(v, m.author);
    if (!authors.includes(who)) authors.push(who);
    chips.set(p.body, authors);
    group.reactions.set(p.reply, chips);
  }
  return { discussions, byId };
}

function sameConversation(v: TeamView, a: TeamMessage, b: TeamMessage) {
  if (a.post.topic.kind === 'direct') return contact(v, a) === contact(v, b);
  return topicKey(a.post.topic) === topicKey(b.post.topic);
}

// A conversation belongs to one room, even when two projects have the same
// channel, people or message ids. Fold before merging so unread replies still
// open their own thread when a newer read message exists in that channel.
export const inboxFilters = ['All', 'Unread', 'Mentions', 'Direct', 'Saved'] as const;
export type InboxFilter = typeof inboxFilters[number];
export type TeamList = 'inbox' | 'threads' | 'todos';

/** What a room lists under Team in the sidebar: its channels, then a direct message with each other member. */
export function sideChats(v: TeamView) {
  return {
    channels: v.channels.map((name) => ({topic: {kind: 'channel', name} as TeamTopic, name})),
    direct: people(v).filter((m) => !mine(v, m.id)).map((m) => ({topic: {kind: 'direct', to: m.id} as TeamTopic, name: m.name, id: m.id})),
  };
}

/** Whether a project's group under Team is open in the sidebar under All projects: as it was
 *  opened or folded by hand, else open while it's the first or holds what shows. */
export function groupOpen(folds: ReadonlyMap<string, boolean>, room: string, first: boolean, active: boolean) {
  return folds.get(room) ?? (first || active);
}

/** Whether the sidebar lights a row under Team: the open room's channel or direct message, while
 *  its group is open to show it (`shown`); none while Team shows Inbox or Threads, its tabs. While
 *  one is lit the Team row isn't, as the Board row isn't while one of its boards shows. */
export function teamRowLit(room: {view: TeamView; place: {to: Destination}} | undefined, shown = true) {
  if (!room) return false;
  if (!shown) return false;
  const {channels, direct} = sideChats(room.view);
  const key = topicKey(room.place.to);
  return [...channels, ...direct].some((c) => topicKey(c.topic) === key);
}

/** A row of Inbox or Threads: the message it shows and what a click on it opens. */
export interface InboxRow {
  /** Which conversation it is, for the row to stay the selected one as messages come. */
  key: string;
  m: TeamMessage;
  topic: TeamTopic;
  thread: boolean;
  /** The message its thread began with, or itself. */
  root: TeamMessage;
  replies: number;
  fresh: boolean;
}

/** What Inbox, Threads and the search list, newest first. `keep` is the key of the row whose
 *  conversation shows beside the list, which stays listed once that has marked it read. */
export function inboxRows(v: TeamView, filter: InboxFilter, saved: string[], threads: boolean, search?: string, keep?: string): InboxRow[] {
  const { byId } = threadsOf(v);
  const unread = new Set(v.unread);
  const row = (m: TeamMessage, key: string, thread: boolean, fresh: boolean): InboxRow => {
    const { root, replies } = byId.get(m.id)!;
    return { key, m, topic: locationOf(v, m), thread, root, replies: replies.length, fresh };
  };
  const messages = [...v.messages].reverse();
  if (search === undefined && !threads && filter !== 'Saved' && filter !== 'Mentions') return conversationRows(v, messages, byId, filter, row, keep);
  const booked = new Set(saved);
  const seen = new Set<string>();
  return messages.flatMap((m) => {
    const group = byId.get(m.id)!;
    if (search !== undefined) {
      const text = [person(v, m.author), topicLabel(v, locationOf(v, m)), m.post.body].join(' ');
      if (!text.toLowerCase().includes(search.toLowerCase().trim())) return [];
    } else if (threads) {
      if (!group.replies.length || seen.has(group.root.id)) return [];
      seen.add(group.root.id);
      return [row(m, threadKey(group), true, group.replies.some((r) => unread.has(r.id)))];
    } else if (filter === 'Saved' ? !booked.has(m.id) : !m.post.mention.some((id) => mine(v, id))) return [];
    return [row(m, 'message:' + m.id, m !== group.root, unread.has(m.id))];
  });
}

const threadKey = (g: Discussion) => 'thread:' + g.root.id;

/** A row for each conversation, at its latest message, and one for each thread with replies you
 *  haven't read, which the channel's own row would hide once something newer is said there. */
function conversationRows(v: TeamView, messages: TeamMessage[], byId: Map<string, Discussion>, filter: InboxFilter,
  row: (m: TeamMessage, key: string, thread: boolean, fresh: boolean) => InboxRow, keep?: string): InboxRow[] {
  const unread = new Set(v.unread);
  // A reaction to a thread's first message is seen in the channel, not in the thread (TeamThread.tsx).
  const inside = (m: TeamMessage) => {
    const g = byId.get(m.id)!;
    return m !== g.root && (g.replies.includes(m) || m.post.reply !== g.root.id);
  };
  const waiting = new Set(messages.filter((m) => unread.has(m.id) && inside(m)).map((m) => byId.get(m.id)!));
  const apart = (m: TeamMessage) => {
    const g = byId.get(m.id)!;
    return inside(m) && (waiting.has(g) || threadKey(g) === keep);
  };
  const topicOf = (m: TeamMessage) => topicKey(locationOf(v, m));
  const freshTopics = new Set(messages.filter((m) => unread.has(m.id) && !inside(m)).map(topicOf));
  const seen = new Set<string>();
  const rows: InboxRow[] = [];
  const add = (r: InboxRow) => {
    if (seen.has(r.key)) return;
    seen.add(r.key);
    if (filter !== 'Unread' || r.fresh || r.key === keep) rows.push(r);
  };
  for (const m of messages) {
    if (filter === 'Direct' && m.post.topic.kind !== 'direct') continue;
    const topic = topicOf(m);
    const fresh = freshTopics.has(topic);
    // The channel's own row, while it has something unread of its own or is the one that shows.
    const own = fresh || keep === 'topic:' + topic;
    if (apart(m)) {
      const g = byId.get(m.id)!;
      add(row(m, threadKey(g), true, waiting.has(g)));
      // Its thread was the last thing said there, so that row speaks for the channel too.
      if (!own) seen.add(topic);
    } else if (!seen.has(topic) && !(own && inside(m))) {
      seen.add(topic);
      const thread = m !== byId.get(m.id)!.root && inside(m);
      add(row(m, thread ? threadKey(byId.get(m.id)!) : 'topic:' + topic, thread, fresh));
    }
  }
  return rows;
}

/** What a shared PR's checks come to, in words: what fails, else what still runs, else that they
 *  pass. Nothing where it has none. */
export function checksSaid(pr: Pick<SharedPull, 'passed' | 'failed' | 'pending'>): string | null {
  const checks = (n: number, one: string, many: string) => `${n} ${n === 1 ? `check ${one}` : `checks ${many}`}`;
  if (pr.failed) return checks(pr.failed, 'fails', 'fail');
  if (pr.pending) return checks(pr.pending, 'running', 'running');
  return pr.passed ? checks(pr.passed, 'passes', 'pass') : null;
}

/** The day a list puts a message under: Today, Yesterday, the weekday for the week before, then its date. */
export function dayLabel(at: number, now: number): string {
  const midnight = (t: number) => new Date(t).setHours(0, 0, 0, 0);
  const days = Math.round((midnight(now) - midnight(at)) / 86_400_000);
  if (days <= 0) return 'Today';
  if (days === 1) return 'Yesterday';
  const date = new Date(at);
  if (days < 7) return date.toLocaleDateString('en-US', { weekday: 'long' });
  return date.toLocaleDateString('en-US', { month: 'short', day: 'numeric', year: date.getFullYear() === new Date(now).getFullYear() ? undefined : 'numeric' });
}

export function pending(v: TeamView) {
  return v.pending.length + (v.identity?.requests.length ?? 0);
}
