import { describe, expect, it } from 'vitest';
import { asMembers, botAnswer, botSpans, completeName, completing, isBot, knownBots, mentioned, mentionPeople, mentionsIn, teamBots } from './teamMentions';
import type { TeamMessage, TeamView } from './types';

const person = (id: string, name: string) => ({id, name, comment: true});
const members = [person('b', 'Sam Chen'), person('c', 'Alex'), person('d', 'Sue.J')];

describe('inline mentions', () => {
  it('matches unique first and full names, preserving author order just once', () => {
    expect(mentioned('Hey @sam! (@Alex), @SAM CHEN and\n@Sue.J.', members)).toEqual(['b', 'c', 'd']);
    expect(mentioned('abc@Alex.com /@Sam @Samuel @Alex.dev @Sam-foo @Alex/notes', members)).toEqual([]);
  });
  it('prefers a unique full name over an alias, including in the completion list', () => {
    const group = [...members, person('e', 'Sam')];
    expect(mentioned('@Sam please look', group)).toEqual(['e']);
    expect(mentioned('@Sam Chen please look', group)).toEqual(['b']);
    expect(completing('@sam', 4, group)?.options[0].id).toBe('e');
    expect(mentioned('@sam', [...group, person('f', 'SAM')])).toEqual([]);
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
  it('leaves following paragraphs, whitespace and punctuation alone on completion', () => {
    expect(completeName('@sa\n\n  example', 1, 3, 'Sam')).toEqual({text: '@Sam\n\n  example', caret: 4});
    expect(completeName('Hi @sa, ok?', 4, 6, 'Sam').text).toBe('Hi @Sam, ok?');
    expect(completeName('@sa  list', 1, 3, 'Sam')).toEqual({text: '@Sam  list', caret: 5});
  });
  it('uses the person behind a computer, and only the intended person in a DM', () => {
    const v: TeamView = {host: 'a', room: 'r', waiting: false, online: true, pending: [], active: [], unread: [],
      channels: [], messages: [], queued: [], error: null, localKeys: {},
      options: {activity: true, titles: true, conversations: true, todos: false, helpers: false, agentLinks: false, agentAsks: false}, members: [...members, person('a', 'Me'), person('mini', 'Computer')], me: 'a', identity: {owners: {mini: 'b'}, requests: [], requesting: null}};
    expect(mentionPeople(v)).toEqual(members);
    expect(mentioned('@Sam @Alex', mentionPeople(v, 'mini'))).toEqual(['b']);
  });
});

describe('bots the team may ask', () => {
  const at = (member: string, bots: {id: string; name: string; emoji?: string}[]) =>
    ({member, feed: {worktrees: [], todos: []}, presence: {looking: null, typing: false, bots}});
  const room = (over: Partial<TeamView> = {}): TeamView => ({host: 'a', room: 'r', waiting: false, online: true, pending: [], unread: [],
    channels: ['general'], messages: [], queued: [], error: null, localKeys: {}, me: 'a',
    options: {activity: true, titles: true, conversations: true, todos: false, helpers: false, agentLinks: false, agentAsks: false},
    members: [person('a', 'Alex'), person('b', 'Sam Chen'), person('mini', 'Mac mini')], identity: {owners: {mini: 'b'}, requests: [], requesting: null},
    active: [at('a', [{id: 'y', name: 'Notes'}]), at('b', [{id: 't', name: 'Triage', emoji: '🦉'}]), at('mini', [{id: 'm', name: 'Deploys'}])], ...over});

  it('are those online computers offer, or in a direct message those of the two computers in it', () => {
    expect(teamBots(room()).map((b) => [b.name, b.computer])).toEqual([['Notes', 'a'], ['Triage', 'b'], ['Deploys', 'mini']]);
    expect(teamBots(room(), (c) => c === 'a' || c === 'mini').map((b) => b.name)).toEqual(['Notes', 'Deploys']);
    expect(teamBots(room({active: [at('a', [])]}))).toEqual([]);
  });
  it('are named with an @ as people are, but never mentioned as one', () => {
    const v = room();
    const all = [...mentionPeople(v), ...asMembers(teamBots(v))];
    const named = mentioned('@Triage and @Sam, does the deploy pass?', all);
    expect(named.filter((id) => !isBot(id))).toEqual(['b']);
    expect(named.filter(isBot)).toEqual(['bot:t']);
    expect(completing('ask @tr', 7, all)?.options.map((o) => o.id)).toEqual(['bot:t']);
  });
  it('take no teammate’s mention, answer only to their whole name, and two of one name both answer', () => {
    const triage = person('t', 'Triage');
    const bot = (id: string, name: string, computer: string) => ({id, name, computer});
    const both = mentionsIn('@Triage can you look?', [triage], [bot('x', 'Triage', 'b')]);
    expect([both.ids, both.asked.map((b) => b.id)]).toEqual([['t'], ['x']]);
    const watcher = [bot('w', 'Deploy watcher', 'b')];
    expect(mentionsIn('@Deploy is it green?', [], watcher).asked).toEqual([]);
    expect(mentionsIn('@deploy watcher, is it green?', [], watcher).asked.map((b) => b.id)).toEqual(['w']);
    expect(mentionsIn('@Deploy watchers', [], watcher).asked).toEqual([]);
    const twins = [bot('1', 'Triage', 'b'), bot('2', 'Triage', 'mini')];
    expect(mentionsIn('Ask @Triage', [], twins).asked.map((b) => b.id)).toEqual(['1', '2']);
    expect(botSpans('mail a@triage.dev or @triage.', twins).map((s) => [s.start, s.end])).toEqual([[21, 28], [21, 28]]);
  });
  it('answer as themselves, which the anchor of their answer says, offered still or not', () => {
    const answer: TeamMessage = {id: 'x', author: 'b', at: 1, post: {topic: {kind: 'channel', name: 'general'}, body: 'There is one.',
      reply: 'q', mention: ['a'], link: null, action: 'discuss', anchor: 'codealong.bot/1/0123/Release notes'}};
    expect(botAnswer(answer)).toEqual({id: '0123', name: 'Release notes'});
    expect(botAnswer({...answer, post: {...answer.post, anchor: 'turn-2'}})).toBeNull();
    expect(botAnswer({...answer, post: {...answer.post, anchor: 'codealong.bot/1/0123/'}})).toBeNull();
    expect(knownBots(room({active: [], messages: [answer]})).map((b) => [b.id, b.name])).toEqual([['bot:0123', 'Release notes']]);
  });
});
