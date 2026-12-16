import { describe, expect, it } from 'vitest';
import { completing, mentioned, mentionPeople } from './teamMentions';
import type { TeamView } from './types';
import { TeamDrafts } from './ui/TeamThread';
import { topicKey } from './team';

const person = (id: string, name: string) => ({id, name, comment: true});
const members = [person('b', 'Sam Chen'), person('c', 'Alex'), person('d', 'Sue.J')];

describe('inline mentions', () => {
  it('matches unique first and full names, preserving author order just once', () => {
    expect(mentioned('Hey @sam! (@Alex), @SAM CHEN and\n@Sue.J.', members)).toEqual(['b', 'c', 'd']);
    expect(mentioned('abc@Alex.com /@Sam @Samuel @Alex.dev @Sam-foo @Alex/notes', members)).toEqual([]);
  });
  it('never guesses which teammate has the same name', () => {
    const group = [...members, person('e', 'Sam Park')];
    expect(mentioned('@Sam', group)).toEqual([]);
    expect(mentioned('@Sam Park', group)).toEqual(['e']);
    expect(mentioned('@Sam Park', [...group, person('f', 'Sam Park')])).toEqual([]);
    expect(completing('hi @s', 5, group)?.options.map((p) => p.id)).toEqual(['b', 'd', 'e']);
    expect(completing('hi @Sam', 7, group)?.whole).toBe(false);
    expect(completing('hi @Sam', 7, members)?.whole).toBe(true);
    expect(completing('user@s', 6, members)).toBeUndefined();
  });
  it('uses the person behind a computer, and only the intended person in a DM', () => {
    const v: TeamView = {host: 'a', room: 'r', waiting: false, online: true, pending: [], active: [], unread: [],
      channels: [], messages: [], queued: [], error: null, localKeys: {},
      options: {activity: true, titles: true, conversations: true, todos: false}, members: [...members, person('a', 'Me'), person('mini', 'Computer')], me: 'a', identity: {owners: {mini: 'b'}, requests: [], requesting: null}};
    expect(mentionPeople(v)).toEqual(members);
    expect(mentioned('@Sam @Alex', mentionPeople(v, 'mini'))).toEqual(['b']);
  });
  it('copies a prompt only into its discussion draft, preserving unsent text', () => {
    const drafts = new TeamDrafts();
    const topic = {kind: 'session' as const, id: 's', owner: 'a'};
    const key = (room: string) => JSON.stringify([room, topicKey(topic), null]);
    drafts.appendPrompt('r', topic, 'First');
    drafts.appendPrompt('r', topic, '@Sam check this');
    expect(drafts.get(key('r'))?.body).toBe('First\n\n@Sam check this');
    expect(drafts.get(key('other'))).toBeUndefined();
  });
});
