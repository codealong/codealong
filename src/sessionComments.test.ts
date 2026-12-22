import { describe, expect, it } from 'vitest';
import { commentsOf, placeNotes, rowAt, type SessionTopic } from './sessionComments';
import type { ThreadRow } from './turnFolds';
import type { TeamMessage, TeamPost, TeamView } from './types';

const topic: SessionTopic = { kind: 'session', owner: 'laptop', id: 's1' };

function message(id: string, at: number, author: string, post: Partial<TeamPost> = {}): TeamMessage {
  return { id, at, author, post: { topic, body: `said ${id}`, anchor: null, reply: null, mention: [], link: null, action: 'discuss', ...post } };
}

function view(messages: TeamMessage[], unread: string[] = []): TeamView {
  return {
    me: 'me', host: 'me', room: 'r1', waiting: false, online: true, pending: [], channels: ['general'], active: [], queued: [], localKeys: {}, error: null,
    members: [{ id: 'me', name: 'Alex', comment: true }, { id: 'laptop', name: 'Sam', comment: true }],
    options: { activity: true, titles: true, conversations: true, todos: false, helpers: false, agentLinks: false, agentAsks: false },
    messages, unread,
  } as TeamView;
}

const row = (at: number): ThreadRow => ({ kind: 'item', item: { at, kind: 'agent', text: `at ${at}`, cursor: at, n: 0, failed: false } });

describe('a session’s comments', () => {
  it('are its discussion, oldest first, without reactions or resolutions', () => {
    const v = view([
      message('b', 20, 'me'),
      message('a', 10, 'laptop', { mention: ['me'] }),
      message('like', 25, 'laptop', { reply: 'b', body: '👍' }),
      message('done', 30, 'laptop', { reply: 'b', action: 'resolve', body: 'Resolved' }),
      message('reply', 40, 'laptop', { reply: 'b', body: 'Fixed in the next turn' }),
      message('elsewhere', 50, 'laptop', { topic: { kind: 'channel', name: 'general' } }),
    ], ['reply']);
    const got = commentsOf(v, topic);
    expect(got.map((c) => [c.id, c.by, c.mine, c.unread])).toEqual([
      ['a', 'Sam', false, false],
      ['b', 'You', true, false],
      ['reply', 'Sam', false, true],
    ]);
  });

  it('go between rows by their time, never inside one', () => {
    const rows = [row(10), { kind: 'turn', id: 't', rows: [row(20), row(30)], calls: 2, summary: '', took: null, hidden: false } as ThreadRow, row(40)];
    expect(rowAt(rows[1])).toBe(20);
    const placed = placeNotes(rows, [{ at: 25 }, { at: 45 }], true).map((p) => ('note' in p ? `note ${p.note.at}` : `row ${rowAt(p.row)}`));
    // The note at 25 falls inside the folded turn of 20 to 30: it goes after the turn.
    expect(placed).toEqual(['row 10', 'row 20', 'note 25', 'row 40', 'note 45']);
  });

  it('wait for the page they fall in, unless it’s read from its start', () => {
    const rows = [row(10), row(20)];
    const words = (fromStart: boolean) => placeNotes(rows, [{ at: 5 }, { at: 15 }], fromStart).map((p) => ('note' in p ? `note ${p.note.at}` : `row ${rowAt(p.row)}`));
    expect(words(false)).toEqual(['row 10', 'note 15', 'row 20']);
    expect(words(true)).toEqual(['note 5', 'row 10', 'note 15', 'row 20']);
    // With none, the rows are as they were.
    expect(placeNotes(rows, [], false).map((p) => 'row' in p && rowAt(p.row))).toEqual([10, 20]);
  });
});
