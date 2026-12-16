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
