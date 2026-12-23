// Shares a dashboard with its project's team, or stops (engine sharing/network/dashboards.rs): who
// they are, which of its sections they'd have, and which stay here. What it says is worked out by
// what sends it, so nothing goes that isn't listed. Yours to do in this window alone: an agent that
// writes a dashboard can't share one.

import { useEffect, useState, type ReactNode } from 'react';
import { dashboardSharing, teamChange } from '../../api';
import { STAYS } from '../../dashboards/model';
import { errorText } from '../../report';
import { names } from '../../teamBots';
import type { DashListed, DashSharing, DashStays } from '../../types';
import { Button, Dialog, Icon } from '../primitives';
import { Reading } from '../Tip';

export function ShareDialog({ d, onChanged, onSaid, onClose }: { d: DashListed; onChanged: () => void; onSaid: (msg: string) => void; onClose: () => void }) {
  const [is, setIs] = useState<DashSharing | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let live = true;
    dashboardSharing(d.id).then((s) => live && setIs(s), (e: unknown) => live && setError(errorText(e)));
    return () => {
      live = false;
    };
  }, [d.id]);
  const shared = is?.shared ?? d.team?.kind === 'shared';
  const change = async () => {
    if (!is) return;
    setBusy(true);
    setError('');
    try {
      await teamChange(is.project, is.room, { kind: 'dashboard', id: d.id, shared: !shared });
      onSaid(shared ? `Stopped sharing ${d.name}.` : `Shared ${d.name} with ${is.project}’s team.`);
      onChanged();
      onClose();
    } catch (e) {
      setError(errorText(e));
      setBusy(false);
    }
  };
  return (
    <Dialog
      className="ca-dash-share"
      title={shared ? `${d.name} is shared with the team` : `Share ${d.name} with the team?`}
      lede={is ? lede(is) : undefined}
      busy={busy}
      onClose={onClose}
      onSubmit={() => void change()}
      aside={error ? <span role="alert" className="ca-form-error">{error}</span> : undefined}
      foot={
        <>
          <Button variant="ghost" size="sm" disabled={busy} onClick={onClose}>
            {shared ? 'Close' : 'Cancel'}
          </Button>
          <Button variant="primary" size="sm" type="submit" disabled={busy || !is}>
            {shared ? 'Stop sharing' : 'Share with the team'}
          </Button>
        </>
      }
    >
      {is ? <What is={is} /> : !error && <Reading what="Reading what they’d see…" place="board" />}
    </Dialog>
  );
}

/** Who has it, or would, and what becomes of their copies. */
function lede(is: DashSharing): string {
  const [who, one] = [names(is.people), is.people.length === 1];
  if (is.shared) return who ? `${who} ${one ? 'has a copy' : 'have copies'} to read. Once you stop, ${one ? 'it goes' : 'each goes'} when their computer next hears from this one.` : `Nobody else is on ${is.project}’s team yet. Whoever joins gets a copy to read.`;
  return `${who ? `${who}, and anyone who joins ${is.project}’s team later, ${one ? 'gets' : 'get'}` : `Nobody else is on ${is.project}’s team yet. Whoever joins gets`} a copy to read. It follows yours while this computer is online, whoever writes it.`;
}

/** The sections the team has beside the ones that stay. */
function What({ is }: { is: DashSharing }) {
  return (
    <div className="ca-dialog-body">
      <div className="ca-dash-share-split">
        <Side title={is.shared ? 'The team has' : 'The team gets'} icon="check">
          {is.goes.map((t, n) => (
            <li key={n}>{t}</li>
          ))}
          <li>{is.goes.length > 0 ? 'What’s added to it from now on' : 'What’s written on it from now on'}</li>
        </Side>
        <Side title="Stays with you" icon="lock">
          {is.stays.map((s, n) => (
            <li key={n}>{stayWords(s)}</li>
          ))}
          <li>Who wrote it, and earlier versions</li>
        </Side>
      </div>
      {!is.shared && <p className="ca-dash-share-note">Read it through first. Agents write it, and may have put something in it that’s only for you.</p>}
    </div>
  );
}

function stayWords(s: DashStays): ReactNode {
  return (
    <>
      {s.some ? `Some of ${s.title}` : s.title} <small>· {STAYS[s.why]}</small>
    </>
  );
}

function Side({ title, icon, children }: { title: string; icon: string; children: ReactNode }) {
  return (
    <section>
      <h3>
        <Icon name={icon} size={14} />
        {title}
      </h3>
      <ul>{children}</ul>
    </section>
  );
}
