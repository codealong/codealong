import { describe, expect, it } from 'vitest';
import type { TeamActivity, TeamMessage, TeamTopic, TeamView } from './types';
import { canPost, draftFrom, messagesFor, sessionOf, topicKey, unreadFor, workOf } from './team';

function checkout(member: string, repo = 'example/web'): TeamActivity {
  return {
    member, presence: {looking: null, typing: false},
    feed: {todos: [{id: '1', title: 'Check ' + member, done: false}], worktrees: [{
      id: 'tree', repo, branch: 'patch', pr: {number: 9, state: 'draft', failed: 0, passed: 2, pending: 1},
      sessions: [{id: 'session', title: 'Plan by ' + member, at: 1, conversation: false, status: 'idle'}],
    }]},
  };
}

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
    options: {activity: true, titles: true, conversations: false, todos: false}, error: null,
  };
}

describe('one team in a project', () => {
  it('keeps both owners even on identical branches and collapses PRs by repository and number', () => {
    const v = view();
    const {trees, pulls} = workOf(v);
    expect(trees).toHaveLength(3);
    expect(Array.from(pulls.values(), (p) => p.owners)).toEqual([['b', 'a'], ['c']]);
    expect(workOf(v, 'a').tasks.map((t) => t.owner)).toEqual(['a']);
    expect(workOf(v, '', 'PLAN BY B').trees.map((t) => t.owner)).toEqual(['b']);
    expect(sessionOf(v, topic)?.title).toBe('Plan by a');
    expect(sessionOf(v, {...topic, owner: 'b'})?.title).toBe('Plan by b');
    expect(topicKey(topic)).not.toBe(topicKey({...topic, owner: 'b'}));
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
