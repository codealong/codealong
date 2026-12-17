import { describe, expect, it } from 'vitest';
import { teamSessionList, toggleSessionPerson } from './boardLists';
import type { TeamSessions } from './types';

function feed(room: string, owner: string, person: string, at: number): TeamSessions {
  const lane = {repo: 'atlas/api', id: 'w', branch: 'fix', pr: null,
    sessions: [{id: 's', status: 'working' as const, at, title: 'Update tests', conversation: true}]};
  return {room, project: room, owner, person, name: person, offline: false, worktrees: [lane, lane]};
}
const feeds = [feed('A', 'sam', 'sam', 3), feed('A', 'mini', 'sam', 4), feed('B', 'sam', 'sam', 8), feed('A', 'pat', 'pat', 6)];
describe('people on Sessions', () => {
  it('nests a recent chain only under its publisher and keeps isolated matches and cycles visible', () => {
    const a = feed('A', 'laptop', 'sam', 1);
    const lane = a.worktrees[0];
    const base = lane.sessions[0];
    lane.sessions.push({...base, id: 'child', parent: 's', at: 2}, {...base, id: 'leaf', parent: 'child', title: 'Deep', at: 9},
      {...base, id: 'cycle', parent: 'cycle', at: 5});
    const list = (query = '') => teamSessionList([feeds[1], a], [], query, 0, [], false).rows;
    expect(list().map((r) => [r.publisher.owner, r.session.id, r.depth])).toEqual([
      ['laptop', 's', 0], ['laptop', 'child', 1], ['laptop', 'leaf', 2], ['mini', 's', 0], ['laptop', 'cycle', 0],
    ]);
    expect(list('deep').map((r) => [r.session.id, r.depth])).toEqual([['leaf', 0]]);
  });
  it('defaults to all people and prefers a recent session once per publisher and room', () => {
    const all = teamSessionList(feeds, [], '', 0, [], false);
    expect(all.mine).toBe(true);
    expect([...all.people.keys()]).toEqual(['sam', 'pat']);
    expect(all.rows.map((r) => r.session.at)).toEqual([8, 6, 4, 3]);
    const chosen = toggleSessionPerson([], 'sam');
    const theirs = teamSessionList(feeds, chosen, '', 0, [], false);
    expect(theirs.mine).toBe(false);
    expect(theirs.rows.map((r) => r.session.at)).toEqual([8, 4, 3]);
    expect(teamSessionList(feeds, ['mine'], '', 0, [], false).rows).toHaveLength(0);
    expect(toggleSessionPerson(chosen, 'mine')).toEqual(['sam', 'mine']);
    expect(toggleSessionPerson(chosen, 'sam')).toEqual([]);
    expect(toggleSessionPerson(chosen, 'all')).toEqual([]);
    expect(teamSessionList([], chosen, '', 0, [], false).mine).toBe(true);
  });
  it('applies search, status, age and personal filters to the shared summaries', () => {
    const found = teamSessionList(feeds, [], 'Sam fix tests', 4, ['working'], false);
    expect(found.rows.map((r) => r.session.at)).toEqual([8, 4]);
    expect(teamSessionList(feeds, [], 'missing', 0, [], false).rows).toHaveLength(0);
    expect(teamSessionList(feeds, [], '', 0, ['needs'], false).rows).toHaveLength(0);
    expect(teamSessionList(feeds, [], '', 0, [], true).rows).toHaveLength(0);
  });
});
