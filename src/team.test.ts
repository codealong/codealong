import { describe, expect, it } from 'vitest';
import type { TeamActivity, TeamMessage, TeamTopic, TeamView } from './types';
import { assigneeChoices, audience, canPost, checksSaid, computers, contact, dayLabel, draftFrom, inboxRows, messagesFor, mine, online, people, person, groupOpen, sessionOf, sideChats, teamRowLit, topicKey, teamPresence, threadsOf, unreadFor, workOf } from './team';

function checkout(member: string, repo = 'example/web'): TeamActivity {
  return {
    member, presence: {looking: null, typing: false},
    feed: {todos: [{id: '1', title: 'Check ' + member, done: false}], worktrees: [{
      id: 'tree', repo, branch: 'patch', pr: {number: 9, state: 'draft', failed: 0, passed: 2, pending: 1},
      sessions: [{id: 'session', title: 'Plan by ' + member, at: 1, conversation: false, status: 'idle'}],
    }]},
  };
}

describe('project identity', () => {
  it('does not collapse separate assignments because another project linked the two computers', () => {
    const a = view(), b = view();
    a.room = 'a'; b.room = 'b';
    a.identity = {owners: {c: 'b'}, requests: [], requesting: null, verified: {b: 'one', c: 'one'}};
    b.identity = {owners: {}, requests: [], requesting: null, verified: {b: 'two', c: 'three'}};
    a.todoPeople = {b: 'one'}; b.todoPeople = {b: 'two', c: 'three'};
    const groups = assigneeChoices([{view: a, project: 'A'}, {view: b, project: 'B'}]);
    expect([...groups.values()].map((g) => g.assignees.get('b'))).toEqual(['two', 'three']);
  });
  it('keeps the assignee when different verified computers represent one person', () => {
    const a = view(), b = view();
    a.room = 'a'; b.room = 'b';
    a.identity = {owners: {c: 'b'}, requests: [], requesting: null, verified: {b: 'one', c: 'one'}};
    b.identity = {owners: {b: 'c'}, requests: [], requesting: null, verified: {b: 'two', c: 'two'}};
    a.todoPeople = {b: 'one'}; b.todoPeople = {c: 'two'};
    const groups = assigneeChoices([{view: a, project: 'A'}, {view: b, project: 'B'}]);
    expect([...groups.values()].map((g) => [...g.assignees])).toEqual([[['a', 'one'], ['b', 'two']]]);
  });
  it('can filter by a person across teams without matching display names or mixing up room tokens', () => {
    const rooms = [view(), view(), view()].map((v, i) => {
      v.room += i;
      v.identity = {owners: {}, requests: [], requesting: null, verified: i === 2 ? {} : {b: 'alias' + i}};
      v.todoPeople = {a: 'mine' + i, b: 'alias' + i};
      return {view: v, project: v.room};
    });
    const options = assigneeChoices(rooms);
    expect(options.size).toBe(3);
    expect(options.get('me')!.label).toBe('Me');
    expect([...options.get('me')!.assignees.values()]).toEqual(['mine0', 'mine1', 'mine2']);
    expect([...options.get('b')!.assignees.values()]).toEqual(['alias0', 'alias1']);
  });
  it('follows returning members for mentions and old posts but pins each new private audience', () => {
    const v = view();
    v.identity = {owners: {c: 'b'}, requesting: null, requests: [], former: {gone: 'Former'},
      previous: {old: 'a'}, admissions: {b: 'grant1', c: 'grant2'}};
    expect(mine(v, 'old')).toBe(true);
    expect(person(v, 'gone')).toBe('Former');
    expect(person(v, 'old')).toBe('A');
    const group = audience(v, 'b');
    expect(JSON.parse(group)).toEqual({b: 'grant1', c: 'grant2'});
    v.identity.admissions!.c = 'fresh';
    expect(audience(v, 'b')).not.toBe(group);
    delete v.identity.admissions!.b;
    expect(audience(v, 'b')).toBe('');
  });
});

const topic: TeamTopic = {kind: 'session', owner: 'a', id: 'session'};
function message(author: string, id: string, destination: TeamTopic): TeamMessage {
  return { id, author, at: 5, post: {
    topic: destination, action: 'discuss', body: 'Try this\nnext', anchor: null, reply: null, mention: [], link: null,
  } };
}
function view(): TeamView {
  return {
    me: 'a', host: 'b', room: 'r', waiting: false, online: true, pending: [],
    members: ['a', 'b', 'c'].map((id) => ({id, name: id.toUpperCase(), comment: id === 'b'})),
    channels: ['general'], active: [checkout('b'), checkout('a'), checkout('c', 'example/api')],
    messages: [], queued: [], unread: [], localKeys: { session: 'local' },
    options: {activity: true, titles: true, conversations: false, todos: false, helpers: false, agentLinks: false, agentAsks: false}, error: null,
  };
}

describe('one team in a project', () => {
  it('lists its channels, then a direct message with everyone else', () => {
    const v = view();
    expect(sideChats(v).channels.map((c) => c.topic)).toEqual([{kind: 'channel', name: 'general'}]);
    expect(sideChats(v).direct.map((c) => c.topic)).toEqual([{kind: 'direct', to: 'b'}, {kind: 'direct', to: 'c'}]);
  });
  it('lights one sidebar row at a time: one under Team while it lists what shows, else the Team row', () => {
    const v = view();
    // Inbox and Threads are Team's tabs, not rows: with neither open, Team's own row is lit.
    expect(teamRowLit(undefined)).toBe(false);
    expect(teamRowLit({view: v, place: {to: {kind: 'channel', name: 'general'}}})).toBe(true);
    expect(teamRowLit({view: v, place: {to: {kind: 'direct', to: 'c'}}})).toBe(true);
    expect(teamRowLit({view: v, place: {to: {kind: 'channel', name: 'gone'}}})).toBe(false);
    expect(teamRowLit({view: v, place: {to: {kind: 'pull', repo: 'example/web', number: 9}}})).toBe(false);
    expect(teamRowLit({view: v, place: {to: topic}})).toBe(false);
    // Under All projects, folding the group that holds the open chat hides its row: Team's is lit.
    expect(teamRowLit({view: v, place: {to: {kind: 'channel', name: 'general'}}}, false)).toBe(false);
  });
  it('opens a project’s group under All projects as it was left, else while it’s first or holds what shows', () => {
    const folds = new Map([['folded', false], ['opened', true]]);
    expect(groupOpen(folds, 'folded', true, true)).toBe(false);
    expect(groupOpen(folds, 'opened', false, false)).toBe(true);
    expect(groupOpen(folds, 'other', true, false)).toBe(true);
    expect(groupOpen(folds, 'other', false, true)).toBe(true);
    expect(groupOpen(folds, 'other', false, false)).toBe(false);
  });
  it('folds each conversation after filtering and keeps unread threads reachable', () => {
    const v = view();
    const root = message('b', 'root', topic);
    const reply = message('b', 'answer', topic);
    reply.post.reply = root.id;
    root.post.mention = ['a'];
    reply.post.mention = ['a'];
    v.messages = [root, reply, message('a', 'latest', topic)];
    v.unread = ['answer'];
    expect(inboxRows(v, 'All', [], false)).toMatchObject([{m: {id: 'latest'}, fresh: false, thread: false}, {m: {id: 'answer'}, fresh: true, thread: true}]);
    expect(inboxRows(v, 'Unread', [], false)).toMatchObject([{m: {id: 'answer'}, fresh: true, thread: true}]);
    expect(inboxRows(v, 'Direct', [], true)).toMatchObject([{m: {id: 'answer'}, replies: 1, thread: true}]);
    expect(inboxRows(v, 'Mentions', [], false).map((r) => r.m.id)).toEqual(['answer', 'root']);
    expect(inboxRows(v, 'Saved', ['root', 'latest'], false).map((r) => r.m.id)).toEqual(['latest', 'root']);
    expect(inboxRows(v, 'All', [], false, 'TRY this').map((r) => r.m.id)).toEqual(['latest', 'answer', 'root']);
  });

  it('gives each unread thread a row, and one row where a thread was the last thing said', () => {
    const v = view();
    const reply = (id: string, to: string) => { const m = message('b', id, topic); m.post.reply = to; return m; };
    v.messages = [message('b', 'one', topic), message('b', 'two', topic), reply('one-a', 'one'), reply('two-a', 'two')];
    v.unread = ['one-a', 'two-a'];
    const ids = (filter: 'All' | 'Unread', keep?: string) => inboxRows(v, filter, [], false, undefined, keep).map((r) => r.m.id + (r.fresh ? '*' : ''));
    expect(ids('All')).toEqual(['two-a*', 'one-a*']);
    // Something unread in the channel itself is a row of its own, at that message and not a thread's.
    v.unread.push('two');
    expect(ids('Unread')).toEqual(['two-a*', 'one-a*', 'two*']);
    // The one that shows beside the list stays there once it's read, under the same key.
    v.unread = [];
    const key = inboxRows({ ...v, unread: ['one-a'] }, 'All', [], false).find((r) => r.fresh)!.key;
    expect([ids('All'), ids('All', key), ids('Unread', key)]).toEqual([['two-a'], ['two-a', 'one-a'], ['one-a']]);
  });

  it('keeps the channel’s own row while it shows, whatever is newer in a thread there', () => {
    const v = view();
    const reply = message('b', 'answer', topic);
    reply.post.reply = 'root';
    v.messages = [message('b', 'root', topic), reply];
    v.unread = ['root', 'answer'];
    const rows = (filter: 'All' | 'Unread', keep?: string) => inboxRows(v, filter, [], false, undefined, keep).map((r) => [r.key, r.m.id, r.fresh]);
    const key = 'topic:' + topicKey(topic);
    expect(rows('All')).toEqual([['thread:root', 'answer', true], [key, 'root', true]]);
    // Read, with the reply still unread.
    v.unread = ['answer'];
    expect(rows('All', key)).toEqual([['thread:root', 'answer', true], [key, 'root', false]]);
    expect(rows('Unread', key)).toEqual([['thread:root', 'answer', true], [key, 'root', false]]);
    // And with the reply read too, where the thread's row would speak for the channel.
    v.unread = [];
    expect(rows('All')).toEqual([['thread:root', 'answer', false]]);
    expect(rows('All', key)).toEqual([[key, 'root', false]]);
  });

  it('names the day a message is under', () => {
    const now = new Date(2026, 11, 22, 9).getTime();
    const at = (month: number, date: number, year = 2026) => dayLabel(new Date(year, month, date, 23).getTime(), now);
    expect([at(11, 22), at(11, 21), at(11, 20), at(11, 1), at(11, 1, 2025)]).toEqual(['Today', 'Yesterday', 'Sunday', 'Dec 1', 'Dec 1, 2025']);
  });

  it('shows the latest DM per person with their incoming and outgoing messages together', () => {
    const v = view();
    const incoming = {kind: 'direct', to: 'a'} as const;
    v.messages = [message('b', '1', incoming), message('c', '2', incoming), message('a', '3', {kind: 'direct', to: 'b'})];
    expect(inboxRows(v, 'Direct', [], false)).toMatchObject([
      {m: {id: '3'}, topic: {to: 'b'}}, {m: {id: '2'}, topic: {to: 'c'}},
    ]);
    v.identity = {owners: {c: 'b'}, requests: [], requesting: null};
    expect(inboxRows(v, 'Direct', [], false)).toMatchObject([{m: {id: '3'}, topic: {to: 'b'}}]);
  });

  it('groups matching branches under their repository without merging owners or losing empty checkouts', () => {
    const v = view();
    v.active[0].feed.worktrees.push({id: 'second', repo: 'example/web', branch: null, pr: null, sessions: []});
    const {repositories} = workOf(v);
    expect([...repositories.keys()]).toEqual(['example/api', 'example/web']);
    expect(repositories.get('example/web')?.map(({tree, owner}) => [tree.branch, owner]))
      .toEqual([[null, 'b'], ['patch', 'b'], ['patch', 'a']]);
    expect([...workOf(v, '', 'plan by a').repositories.keys()]).toEqual(['example/web']);
    expect(workOf(v, 'b').repositories.get('example/web')).toHaveLength(2);
  });

  it('keeps both owners even on identical branches and collapses PRs by repository and number', () => {
    const v = view();
    const {trees, pulls} = workOf(v);
    expect(trees).toHaveLength(3);
    expect(Array.from(pulls.values(), (p) => p.owners)).toEqual([['b', 'a'], ['c']]);
    expect(workOf(v, 'a').trees.map((t) => t.owner)).toEqual(['a']);
    expect(workOf(v, '', 'PLAN BY B').trees.map((t) => t.owner)).toEqual(['b']);
    expect(sessionOf(v, topic)?.title).toBe('Plan by a');
    expect(sessionOf(v, {...topic, owner: 'b'})?.title).toBe('Plan by b');
    expect(topicKey(topic)).not.toBe(topicKey({...topic, owner: 'b'}));
  });

  it('finds saved work without marking its owner online or replacing newer live PR checks', () => {
    const v = view();
    v.replicated = true;
    v.cached = v.active.splice(0, 1);
    v.cached[0].feed.worktrees[0].pr!.passed = 0;
    expect(workOf(v, 'b').trees).toHaveLength(1);
    expect(workOf(v, '', 'plan by b').trees).toHaveLength(1);
    expect(sessionOf(v, {...topic, owner: 'b'})?.conversation).toBe(false);
    expect([...workOf(v).pulls.values()][0].pr.passed).toBe(2);
    expect(v.active.some((a) => a.member === 'b')).toBe(false);
  });

  it('allows a viewer to chat while keeping PRs and sessions read only', () => {
    const v = view();
    expect(canPost(v, topic)).toBe(false);
    expect(canPost(v, {kind: 'pull', repo: 'example/web', number: 9})).toBe(false);
    expect(canPost(v, {kind: 'channel', name: 'general'})).toBe(true);
    expect(canPost(v, {kind: 'direct', to: 'b'})).toBe(true);
    expect(canPost(v, {kind: 'direct', to: 'unknown'})).toBe(false);
    v.members[0].comment = true;
    expect(canPost(v, topic)).toBe(true);
    // A PR is discussed on GitHub, whoever may comment here.
    expect(canPost(v, {kind: 'pull', repo: 'example/web', number: 9})).toBe(false);
  });

  it('groups people without changing which computer owns a session or has comment access', () => {
    const v = view();
    v.identity = {owners: {a: 'b'}, requests: [], requesting: null};
    v.cached = v.active.splice(0, 1);
    expect(people(v).map((m) => m.id)).toEqual(['b', 'c']);
    expect(computers(v, 'b').map((m) => m.id)).toEqual(['a', 'b']);
    expect(person(v, 'a')).toBe('B');
    expect(online(v, 'b')).toBe(true);
    expect(mine(v, 'b')).toBe(true);
    expect(mine(v, 'c')).toBe(false);
    expect(canPost(v, topic)).toBe(false);
    expect(canPost(v, {kind: 'direct', to: 'b'})).toBe(false);
    const work = workOf(v, 'b');
    expect(work.trees.map((t) => t.owner)).toEqual(['a', 'b']);
    expect([...work.pulls.values()][0].owners).toEqual(['b']);
    expect(sessionOf(v, topic)?.title).toBe('Plan by a');
    expect(sessionOf(v, {...topic, owner: 'b'})?.title).toBe('Plan by b');
  });

  it('groups direct messages in both directions but preserves the device for replies', () => {
    const v = view();
    v.identity = {owners: {c: 'b'}, requests: [], requesting: null};
    const dm: TeamTopic = {kind: 'direct', to: 'b'};
    v.messages = [message('b', '1', {kind: 'direct', to: v.me}), message('a', '2', {kind: 'direct', to: 'c'}),
      message('c', '3', {kind: 'direct', to: v.me}), message('b', '4', topic)];
    v.unread = ['1', '3'];
    expect(messagesFor(v, dm).map((m) => contact(v, m))).toEqual(['b', 'c', 'c']);
    expect(unreadFor(v)(dm)).toBe(2);
    expect(canPost(v, {kind: 'direct', to: 'c'})).toBe(false);
    v.identity.owners = {};
    expect(messagesFor(v, dm).map((m) => m.id)).toEqual(['1']);
  });

  it('keys each private conversation to the other participant, in both directions', () => {
    const v = view();
    const direct: TeamTopic = {kind: 'direct', to: 'b'};
    v.messages = [message('b', '1', {kind: 'direct', to: v.me}), message('a', '2', direct),
      message('c', '3', {kind: 'direct', to: v.me}), message('b', '4', topic)];
    v.unread = ['1', '3', '4'];
    expect(messagesFor(v, direct).map((m) => m.id)).toEqual(['1', '2']);
    expect(messagesFor(v, topic).map((m) => m.id)).toEqual(['4']);
    expect(unreadFor(v)(direct)).toBe(1);
    expect(unreadFor(v)(topic)).toBe(1);
    expect(draftFrom(v, [v.messages[3]])).toBe('Feedback from B on A · Plan by a\n> Try this\n> next');
  });
});

describe('project discussions', () => {
  it('never sends DM typing or transfers typing between visible composers', () => {
    const dm = {kind: 'direct', to: 'c'} as const;
    const channel = {kind: 'channel', name: 'general'} as const;
    expect(teamPresence(dm, undefined, topicKey(dm))).toEqual({looking: null, typing: false});
    expect(teamPresence(dm, topic, topicKey(dm))).toEqual({looking: topic, typing: false});
    expect(teamPresence(channel, topic, topicKey(channel)).typing).toBe(false);
    expect(teamPresence(channel, topic, topicKey(topic)).typing).toBe(true);
  });

  it('counts a reaction once per person', () => {
    const v = view();
    v.identity = {owners: {c: 'a'}, requests: [], requesting: null};
    v.messages = [message('b', 'root', topic), ...['a', 'c'].map((id) => {
      const m = message(id, id, topic);
      m.post.reply = 'root';
      m.post.body = '🎉';
      return m;
    })];
    expect(threadsOf(v).discussions[0].reactions.get('root')?.get('🎉')).toEqual(['a']);
  });

  it('groups late parents and emoji replies without hiding comments or attachments', () => {
    const v = view();
    const root = message('a', 'root', topic);
    const reply = message('b', 'answer', topic);
    const chip = message('a', 'chip', topic);
    const link = message('b', 'link', topic);
    reply.post.reply = root.id;
    chip.post.reply = link.post.reply = reply.id;
    chip.post.body = link.post.body = '👍';
    link.post.link = topic;
    v.messages = [reply, root, chip, link];
    const {discussions, byId} = threadsOf(v);
    expect(discussions).toHaveLength(1);
    expect(byId.get(link.id)?.root).toBe(root);
    expect(discussions[0].replies).toEqual([reply, link]);
    expect(discussions[0].reactions.get(reply.id)?.get('👍')).toEqual(['a']);
  });

  it('never follows a reply reference between a DM, another computer and a channel', () => {
    const v = view();
    const first = message('b', 'secret', {kind: 'direct', to: 'a'});
    const other = message('c', 'other', {kind: 'direct', to: 'a'});
    const post = message('a', 'public', {kind: 'channel', name: 'general'});
    other.post.reply = post.post.reply = first.id;
    v.messages = [first, other, post];
    expect(threadsOf(v).discussions.map((g) => g.root.id)).toEqual(['secret', 'other', 'public']);
  });
});

describe('checksSaid', () => {
  it('says what fails, else what runs, else that they pass', () => {
    expect(checksSaid({ passed: 3, failed: 1, pending: 2 })).toBe('1 check fails');
    expect(checksSaid({ passed: 3, failed: 0, pending: 2 })).toBe('2 checks running');
    expect(checksSaid({ passed: 11, failed: 0, pending: 0 })).toBe('11 checks pass');
    expect(checksSaid({ passed: 0, failed: 0, pending: 0 })).toBeNull();
  });
});
