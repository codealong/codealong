import { describe, expect, it } from 'vitest';
import { answeredBy, changes, learnedIn, moveOut, onlyYours, points, sharedWords, standing, toAdd, yourCopy } from './teamBots';
import type { TeamBot, TeamMessage } from './types';

const who = (name: string, mine = false) => ({ person: name.toLowerCase(), name, mine });
const ID = 'd'.repeat(64);
const bot = (over: Partial<TeamBot> = {}): TeamBot => ({
  id: ID, project: 'Northwind', room: 'r', name: 'Deploys', emoji: '🚀', prompt: 'One.', version: 'v2', sharedBy: who('Sam'), sharedAt: 1, changedBy: who('Sam'), changedAt: 2,
  people: [{ who: who('Alex', true), current: false }, { who: who('Sam'), since: 1, current: true }, { who: who('Maya'), since: 2, current: true }], memory: [], yours: false, ...over,
});

describe('a bot the team shares', () => {
  it('is one to add until you have a copy on any computer of yours', () => {
    const had = bot({ id: 'e'.repeat(64), people: [{ who: who('Alex', true), since: 3, current: true }] });
    expect(yourCopy(bot())).toBeUndefined();
    expect(toAdd([bot(), had], 'Northwind').map((b) => b.id)).toEqual([ID]);
    expect(toAdd([bot(), had], 'Atlas')).toEqual([]);
    expect(sharedWords(bot())).toBe('Shared by Sam · Maya has a copy too');
  });

  it('has a change wait for you until you take it or pass on it', () => {
    const copy = (version: string, passed?: string) => ({ shared: { room: 'r', id: ID, version, passed } });
    expect(standing(bot(), copy('v2'))).toBe('current');
    expect(standing(bot(), copy('v1'))).toBe('new');
    expect(standing(bot(), copy('v1', 'v2'))).toBe('passed');
    expect(standing(bot({ version: 'v3' }), copy('v1', 'v2'))).toBe('new');
  });

  it('shows what a copy learned under the answer it gave in that thread', () => {
    const say = (id: string, author: string, at: number) => ({ id, author, at, post: {} }) as unknown as TeamMessage;
    const said = [say('a', 'sam', 10), say('b', 'maya', 20), say('c', 'sam', 30), say('d', 'sam', 50)];
    const root = 'f'.repeat(64);
    const memory = [{ id: 'm', text: 'Run migrate first.', from: '#general', thread: root.slice(0, 20), byHand: false, who: who('Sam'), at: 40 }];
    const under = learnedIn([bot({ memory })], root, said, () => ID.slice(0, 32), (computer, person) => computer === person);
    expect([...under.keys()]).toEqual(['c']);
    expect(learnedIn([bot({ memory })], 'a'.repeat(64), said, () => ID.slice(0, 32), () => true).size).toBe(0);
    expect(answeredBy([bot()], ID.slice(0, 32))?.name).toBe('Deploys');
  });
});

describe('sharing instructions written for yourself', () => {
  const text = 'You keep the deploys. Work from /Users/me/projects/northwind-api, and tell Alex when one fails.\n- Never start one.\n- Logs are in `~/logs/deploys`. Read them first.';

  it('finds the folders and your name', () => {
    expect(onlyYours(text, ['Alex Rivera'])).toEqual(['/Users/me/projects/northwind-api', 'Alex', '~/logs/deploys']);
    expect(onlyYours('Alexandria runs it, not @alex or north/Alex.', ['Alex'])).toEqual([]);
  });

  it('moves the sentences that name them, and leaves the rest as it was', () => {
    expect(moveOut(text, onlyYours(text, ['Alex']))).toEqual({
      shared: 'You keep the deploys.\n- Never start one.\n- Read them first.',
      own: 'Work from /Users/me/projects/northwind-api, and tell Alex when one fails.\n- Logs are in `~/logs/deploys`.',
    });
  });

  it('offers what the notes list, once each', () => {
    expect(points('# Notes\n- The signing key rotates every 90 days.\n- short\n1. [x] Staging has no receipts service.\nProse.\n- The signing key rotates every 90 days.')).toEqual(['The signing key rotates every 90 days.', 'Staging has no receipts service.']);
  });
});

it('says what changed, sentence by sentence', () => {
  expect(changes('Look after deploys. Never start one.', 'Look after deploys. Start staging when asked. Never start one.')).toEqual([
    { kind: 'same', text: 'Look after deploys.' }, { kind: 'new', text: 'Start staging when asked.' }, { kind: 'same', text: 'Never start one.' }]);
  expect(changes('One.', 'Two.').map((c) => c.kind)).toEqual(['old', 'new']);
});
