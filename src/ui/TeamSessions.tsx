// Whose sessions Sessions lists (teammates.ts), in the bar over it beside View: yours, as it starts,
// a teammate's beside or instead of them, or everyone's. A teammate's are rows like yours, with
// their name on a badge (DeviceBadge.tsx `TeammateBadge`), and open in the session's own panel,
// read only (TeammateSession.tsx). One person's linked computers are one choice.
import type { useTeammates } from '../useTeammates';
import { Whose } from './ListBar';

type Team = ReturnType<typeof useTeammates>;

export function PeopleFilter({ team }: { team: Team }) {
  const { people, picked, toggle } = team;
  const warning = team.error && (
    <div className="ca-device-banner" role="alert">
      Couldn’t read teammates’ sessions · {team.error}
    </div>
  );
  if (!people.size) return warning || null;
  return (
    <>
      {warning}
      <Whose of="sessions" who={['mine', 'all']} people={people} picked={picked.length ? picked : ['all']} onPick={toggle} />
    </>
  );
}
