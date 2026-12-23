import { describe, expect, it, vi } from 'vitest';
import { includePerson, isTeammateKey, isToldTeammate, listsMine, MINE, pictureFrom, sameWorkMessage, teamKeyOf, teammateKey, teammateLanes, toggleWhose, WHOSE_START, whosePicked, withTeammates } from './teammates';
import type { Lane } from './types';

const people = new Map([['sam', 'Sam'], ['pat', 'Pat']]);
const lane = (person: string) => ({ id: `team:r:${person}:w`, teammate: { name: person, person, room: 'r', owner: person, offline: false } }) as unknown as Lane;
const lanes = [lane('sam'), lane('pat'), { id: '/Users/me/projects/northwind' } as unknown as Lane];

describe('where a session’s picture is asked for', () => {
  it('is the machine it’s on, a teammate’s computer by the session’s key, and nowhere for one here', () => {
    expect(pictureFrom('@a1b2c3d4e5:claude:claude:abc')).toBe('a1b2c3d4e5');
    expect(pictureFrom('team:r1:laptop:s1')).toBe('team:r1:laptop:s1');
    expect(pictureFrom('claude:claude:abc')).toBeNull();
  });
});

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

describe('a teammate’s session shown or written about from elsewhere', () => {
  const at = (project: string) => {
    const to = { project, projects: ['Kestrel', 'Northwind'], pickProject: vi.fn(), show: vi.fn(), write: vi.fn() };
    const rest = vi.fn();
    return { ...to, rest, reveal: withTeammates(rest, to) };
  };

  it('is shown in the project that lists it, and what’s none of its goes on', () => {
    const a = at('Kestrel');
    a.reveal({ kind: 'teammate', key: 'team:r:o:s', project: 'Northwind' });
    expect(a.pickProject).toHaveBeenCalledWith('Northwind');
    expect(a.show).toHaveBeenCalledWith('team:r:o:s');
    expect(a.write).not.toHaveBeenCalled();
    a.reveal({ kind: 'todo', id: 't' });
    expect(a.rest).toHaveBeenCalledWith({ kind: 'todo', id: 't' });
    // A team in a project with no worktree here is listed under All projects alone.
    a.reveal({ kind: 'teammate', key: 'team:r:o:s', project: 'Atlas' });
    expect(a.pickProject).toHaveBeenLastCalledWith('All projects');
    // All projects lists every one, and so does its own.
    for (const project of ['All projects', 'Northwind']) {
      const b = at(project);
      b.reveal({ kind: 'teammate', key: 'team:r:o:s', project: 'Northwind' });
      expect(b.pickProject).not.toHaveBeenCalled();
    }
  });

  it('starts a message instead, with words for you to change', () => {
    const a = at('All projects');
    a.reveal({ kind: 'teammate', key: 'team:r:o:s', project: 'Northwind', message: sameWorkMessage('Checkout retry', 'Retry failed checkouts') });
    expect(a.write).toHaveBeenCalledWith({ key: 'team:r:o:s', project: 'Northwind', text: 'Is your session “Checkout retry” the same work as my “Retry failed checkouts”?' });
    expect(a.show).not.toHaveBeenCalled();
    expect(sameWorkMessage(null, null)).toBe('Is your session still under way? I may be on the same work.');
  });

  it('knows an agent’s id for one from a window’s key', () => {
    expect(isToldTeammate('teammate:0123456789abcdef')).toBe(true);
    for (const other of ['teammate:', 'teammate:xyz', 'team:r:o:s', 'claude:claude:abc']) expect(isToldTeammate(other), other).toBe(false);
  });
});
