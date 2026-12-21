import { describe, expect, it } from 'vitest';
import { includePerson, isTeammateKey, listsMine, MINE, teamKeyOf, teammateKey, teammateLanes, toggleWhose, WHOSE_START, whosePicked } from './teammates';
import type { Lane } from './types';

const people = new Map([['sam', 'Sam'], ['pat', 'Pat']]);
const lane = (person: string) => ({ id: `team:r:${person}:w`, teammate: { name: person, person, room: 'r', owner: person, offline: false } }) as unknown as Lane;
const lanes = [lane('sam'), lane('pat'), { id: '/Users/me/projects/northwind' } as unknown as Lane];

describe('whose sessions Sessions lists', () => {
  it('starts with yours alone', () => {
    expect(WHOSE_START).toEqual([MINE]);
    expect(listsMine(WHOSE_START, people)).toBe(true);
    expect(teammateLanes(lanes, WHOSE_START, people, false)).toEqual([]);
  });

  it('lists everyone’s with nobody picked, and a teammate’s beside or instead of yours', () => {
    expect(listsMine([], people)).toBe(true);
    expect(teammateLanes(lanes, [], people, false).map((l) => l.id)).toEqual(['team:r:sam:w', 'team:r:pat:w']);
    expect(listsMine([MINE, 'sam'], people)).toBe(true);
    expect(teammateLanes(lanes, [MINE, 'sam'], people, false).map((l) => l.id)).toEqual(['team:r:sam:w']);
    expect(listsMine(['pat'], people)).toBe(false);
    expect(teammateLanes(lanes, ['pat'], people, false).map((l) => l.id)).toEqual(['team:r:pat:w']);
  });

  it('lists yours alone when what’s picked names nobody the team still has', () => {
    expect(whosePicked(['gone'], people)).toEqual([]);
    expect(listsMine(['gone'], people)).toBe(true);
    expect(teammateLanes(lanes, ['gone'], people, false)).toEqual([]);
    // Before the team is read, nobody else is known.
    expect(listsMine(['sam'], new Map())).toBe(true);
  });

  it('leaves teammates out where a filter goes by what only yours have', () => {
    expect(teammateLanes(lanes, [], people, true)).toEqual([]);
  });

  it('keeps the last one picked, and All picks everyone’s', () => {
    expect(toggleWhose([MINE], 'sam')).toEqual([MINE, 'sam']);
    expect(toggleWhose([MINE, 'sam'], MINE)).toEqual(['sam']);
    expect(toggleWhose(['sam'], 'sam')).toEqual(['sam']);
    expect(toggleWhose(['sam'], 'all')).toEqual([]);
    expect(toggleWhose([], MINE)).toEqual([MINE]);
  });

  it('picks a teammate too to show a session of theirs, unless everyone’s are listed', () => {
    expect(includePerson([MINE], 'sam')).toEqual([MINE, 'sam']);
    expect(includePerson([MINE, 'sam'], 'sam')).toEqual([MINE, 'sam']);
    expect(includePerson([], 'sam')).toEqual([]);
  });

  it('knows a teammate’s key from any other', () => {
    expect(isTeammateKey('team:r:sam:s')).toBe(true);
    expect(isTeammateKey('claude:claude:abc')).toBe(false);
    expect(isTeammateKey('@mini:claude:claude:abc')).toBe(false);
    expect(teamKeyOf(teammateKey('r1', 'laptop', 's1'))).toEqual({ room: 'r1', owner: 'laptop', id: 's1' });
    for (const other of ['claude:claude:abc', 'team:r1:laptop', 'team:r1::s1', 'team:r1:a:b:c']) expect(teamKeyOf(other)).toBeNull();
  });
});
