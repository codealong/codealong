// The people filter covers all of your devices together. Foreign sessions
// always open a read-only team discussion, never a local session panel.
import { useState } from 'react';
import { ago } from '../format';
import type { useTeamSessions } from '../useTeamSessions';
import { useOpenTeamSession } from './ProjectTeam';
import { Button, cx, Icon, Row, SectionHeader, STATUS_WORD, StatusGlyph } from './primitives';

type Team = ReturnType<typeof useTeamSessions>;

export function PeopleFilter({team}: {team: Team}) {
  const {people, picked, toggle} = team;
  const warning = team.error && <div className="ca-device-banner" role="alert">Couldn’t refresh team sessions · {team.error}</div>;
  if (!people.size) return warning || null;
  const names = [...people.values()];
  return <>{warning}<div className="ca-session-people" role="group" aria-label="Whose sessions">
    <Icon name="users" size={14} />
    <button type="button" aria-pressed={!picked.length} onClick={() => toggle('all')}>All</button>
    <button type="button" aria-pressed={picked.includes('mine')} onClick={() => toggle('mine')}>Mine</button>
    {[...people].map(([id, name]) =>
      <button type="button" key={id} aria-pressed={picked.includes(id)} onClick={() => toggle(id)}>
        {name}{names.indexOf(name) !== names.lastIndexOf(name) && ' · ' + id.slice(0, 6)}
      </button>)}
  </div></>;
}

export function TeammateRows({team, now}: {team: Team; now: number}) {
  const open = useOpenTeamSession();
  const [more, setMore] = useState(false);
  const [folded, setFolded] = useState(false);
  const {rows, mine} = team;
  let limit = 5;
  while (rows[limit]?.depth) limit++;
  if (!rows.length || !open) return null;
  return <>
    <SectionHeader icon="users" label="Teammates" count={rows.length} folded={folded} onToggle={() => setFolded(!folded)} />
    {!folded && (mine && !more ? rows.slice(0, limit) : rows).map(({key, publisher, lane, session, depth}) => {
      const {room, owner, name, project, offline} = publisher;
      const title = session.title || 'Shared session';
      return <Row className={cx("ca-lane ca-shared-row", depth > 0 && "is-helper", depth > 1 && "is-grandchild")} key={key} label={name + ' · ' + title}>
        <button type="button" title="Open read-only session and discussion"
          onClick={() => open({project, room, to: {kind: 'session', owner, id: session.id}})}>
          {session.parent && <Icon name="subtask" size={14} />}
          <StatusGlyph status={session.status} size={15} title={STATUS_WORD[session.status]} />
          <span className="ca-shared-text">
            <span className="ca-lane-line1"><strong>{name}</strong> · {title}</span>
            <span className="ca-lane-sub">{[session.parent && 'Helper', project, lane.repo, lane.branch].filter(Boolean).join(' · ')}</span>
          </span>
          <span>{offline ? 'Offline' : STATUS_WORD[session.status]} · {ago(session.at, now)}</span>
          <Icon name="chevron-right" size={14} />
        </button>
      </Row>;
    })}
    {!folded && mine && rows.length > limit && <Button size="sm" variant="ghost" onClick={() => setMore(!more)}>
      {more ? 'Show fewer' : 'Show all ' + rows.length + ' team sessions'}
    </Button>}
  </>;
}
