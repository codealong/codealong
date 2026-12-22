// The teammates' sessions a bot's post or ask is about (`teammate:…`, as `codealong sessions team`
// names them to an agent): whose each is and what it's called, a click from it in Sessions, and a
// message to its person, started in Team for you to change and send. The bot itself never writes
// to a teammate. The id says nothing by itself, so the engine is asked which session it is
// (`team_named`), and one nobody shares any more shows nothing: the post's words name it.

import { useEffect, useMemo, useState } from 'react';
import { showMain, teamNamed } from '../api';
import { codealongNameOf } from '../codealongLinks';
import { isToldTeammate, sameWorkMessage } from '../teammates';
import type { ToldTeammate } from '../types';
import { linkHost } from './PrLink';
import { Button, Chip, Icon } from './primitives';
import './BotTeammates.css';

/** The title of the first session of yours a post is about, for the message to name it. */
function yoursIn(about: readonly string[]): string | null {
  for (const a of about) {
    const link = codealongNameOf(a.trim());
    const session = link?.kind === 'session' ? linkHost.resolveSession(link.name, null)?.session : null;
    if (session) return session.title;
  }
  return null;
}

export function BotTeammates({ about }: { about: readonly string[] | null | undefined }) {
  const ids = useMemo(() => (about ?? []).map((a) => a.trim()).filter(isToldTeammate).join(' '), [about]);
  const [found, setFound] = useState<ToldTeammate[]>([]);
  useEffect(() => {
    if (!ids) return;
    let left = false;
    // One that can't be asked about is as one no longer shared.
    void Promise.all(ids.split(' ').map((id) => teamNamed(id).catch(() => null))).then((got) => {
      if (!left) setFound(got.filter((n) => n !== null));
    });
    return () => {
      left = true;
    };
  }, [ids]);
  if (!ids || found.length === 0) return null;
  return (
    <div className="ca-botteam">
      {found.map((t) => (
        <span key={t.key} className="ca-botteam-one">
          <Chip title={`${t.name}’s session, shared with the team`} does="show it in Sessions" act={() => void showMain({ kind: 'teammate', key: t.key, project: t.project })}>
            <Icon name="user" size={11} />
            <span className="ca-botteam-title">{t.title ? `${t.name} · ${t.title}` : `${t.name}’s session`}</span>
          </Chip>
          <Button size="sm" icon="message-circle" title={`Start a direct message to ${t.name} about it. Nothing is sent until you send it.`}
            onClick={() => void showMain({ kind: 'teammate', key: t.key, project: t.project, message: sameWorkMessage(t.title, yoursIn(about ?? [])) })}>
            Message {t.name.split(' ')[0]}
          </Button>
        </span>
      ))}
    </div>
  );
}
