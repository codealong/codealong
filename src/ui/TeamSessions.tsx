// Whose sessions Sessions lists (teammates.ts), at the end of its bar across from View: Mine, as it
// starts, a teammate's beside or instead of yours, or All. A teammate's are rows like yours, with
// their name on a badge (DeviceBadge.tsx `TeammateBadge`), and open in the session's own panel,
// read only (TeammateSession.tsx). One person's linked computers are one choice.
import type { useTeammates } from '../useTeammates';
import { MINE } from '../teammates';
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
  const names = [...people.values()];
  return (
    <>
      {warning}
      <Whose className="ca-session-people" label="Whose sessions">
        <button type="button" aria-pressed={picked.includes(MINE)} title="Your own sessions" onClick={() => toggle(MINE)}>
          Mine
        </button>
        {[...people].map(([id, name]) => (
          <button type="button" key={id} aria-pressed={picked.includes(id)} title={`${name}’s shared sessions`} onClick={() => toggle(id)}>
            {name}
            {names.indexOf(name) !== names.lastIndexOf(name) && ` · ${id.slice(0, 6)}`}
          </button>
        ))}
        <button type="button" aria-pressed={picked.length === 0} title="Yours and every teammate’s" onClick={() => toggle('all')}>
          All
        </button>
      </Whose>
    </>
  );
}
