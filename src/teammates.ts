// Teammates' shared sessions beside yours in Sessions, as your other devices' are: rows like any
// session, each with whose it is on a badge, and the session's own panel when picked, read only,
// its box taking comments for the team instead of messages (TeammateSession.tsx). The engine makes
// their lanes from the team's shared feeds (sharing/teamlanes.rs), keyed `team:<room>:<owner>:<id>`;
// they go into Sessions alone, never the board, the bar or what waits on you.
//
// Whose sessions Sessions lists is picked at the end of its bar (TeamSessions.tsx `PeopleFilter`):
// yours (`mine`), as it starts, any teammates beside or instead of yours, or everyone's (none
// picked). These are its rules.

import type { Lane } from './types';

/** Yours, among whose sessions are picked. */
export const MINE = 'mine';

/** What every teammate's session and worktree key starts with (teamlanes.rs `PREFIX`). */
const TEAM_PREFIX = 'team:';

/** Whose sessions are picked as it starts: yours alone. */
export const WHOSE_START: readonly string[] = [MINE];

/** Whether a session's key is a teammate's. */
export function isTeammateKey(key: string): boolean {
  return key.startsWith(TEAM_PREFIX);
}

/** Where a teammate's session is shared, read off its key (teamlanes.rs `Key`): the team's room,
 *  the computer whose feed shares it, and its id there. None for any other key. */
export function teamKeyOf(key: string): { room: string; owner: string; id: string } | null {
  if (!isTeammateKey(key)) return null;
  const parts = key.slice(TEAM_PREFIX.length).split(':');
  return parts.length === 3 && parts.every(Boolean) ? { room: parts[0], owner: parts[1], id: parts[2] } : null;
}

/** The key a teammate's session is listed by (teamlanes.rs `Key::of`). */
export function teammateKey(room: string, owner: string, id: string): string {
  return `${TEAM_PREFIX}${room}:${owner}:${id}`;
}

/** Of what's picked, what still names someone: you, or a teammate the team still lists. Until
 *  the team is read nobody else is known, so what's picked is yours alone, as it starts. */
export function whosePicked(picked: readonly string[], people: ReadonlyMap<string, string>): string[] {
  return picked.filter((id) => id === MINE || people.has(id));
}

/** Whether your own sessions are listed: with nobody picked (everyone's), or you among them. A
 *  pick that names nobody known any more lists yours, as it starts. */
export function listsMine(picked: readonly string[], people: ReadonlyMap<string, string>): boolean {
  const known = whosePicked(picked, people);
  return picked.length === 0 || known.length === 0 || known.includes(MINE);
}

/** Picks `id` too, or leaves it out, or with `all` everyone's. The last one picked stays picked:
 *  everyone's is a choice of its own. */
export function toggleWhose(picked: readonly string[], id: string): string[] {
  if (id === 'all') return [];
  if (!picked.includes(id)) return [...picked, id];
  const rest = picked.filter((p) => p !== id);
  return rest.length === 0 ? [...picked] : rest;
}

/** Picks a teammate too, so a session of theirs shown from elsewhere is listed: none while
 *  everyone's are. */
export function includePerson(picked: readonly string[], person: string): string[] {
  return picked.length === 0 || picked.includes(person) ? [...picked] : [...picked, person];
}

/** The teammates' worktrees listed for what's picked: everyone's with nobody picked, else those of
 *  the people picked. None where what's narrowed goes by what only your own sessions have (a
 *  device, an agent, a label). */
export function teammateLanes(lanes: readonly Lane[], picked: readonly string[], people: ReadonlyMap<string, string>, personalOnly: boolean): Lane[] {
  if (personalOnly) return [];
  const known = whosePicked(picked, people);
  if (picked.length > 0 && known.every((id) => id === MINE)) return [];
  return lanes.filter((l) => l.teammate && (known.length === 0 || known.includes(l.teammate.person)));
}
