// Which of your other devices something is on: a colored square and the device's name in a
// neutral chip, as labels are drawn, since the color names a device, not a status. This device's
// own worktrees and sessions carry none, so the usual case stays quiet. Resting the pointer on it
// shows the machine's card (MachineChip.tsx) in the windows that have room for one (`YourMachines`);
// elsewhere, and where a dialog would cover it (`plain`), its tooltip has the whole name. A click is
// still the row's. A teammate's carry whose
// they are the same way (`TeammateBadge`), with a person where a device has its color.

import { useContext } from 'react';
import { deviceLabel } from '../devices';
import { agoPhrase } from '../format';
import type { DeviceTag, TeammateTag } from '../types';
import { useHoverCard } from './HoverCard';
import { MachineCard, YourMachines } from './MachineChip';
import { Icon } from './primitives';

interface DeviceBadgeProps {
  device: Pick<DeviceTag, 'name' | 'short' | 'color' | 'online' | 'lastSeen'>;
  now: number;
  /** A tooltip, not a card. */
  plain?: boolean;
}

export function DeviceBadge({ device, now, plain }: DeviceBadgeProps) {
  const card = useHoverCard();
  const machines = useContext(YourMachines);
  const machine = plain ? undefined : machines?.devices.find((d) => d.short === device.short);
  const away = !device.online;
  const title = `On ${device.name}${away ? (device.lastSeen ? `, away: as of ${agoPhrase(device.lastSeen, now)}` : ', away') : ''}`;
  return (
    <>
      <span
        ref={(el) => void (card.anchor.current = el)}
        className={away ? 'ca-devbadge is-away' : 'ca-devbadge'}
        // Empty, it keeps its row's own tooltip off the card.
        title={machine ? '' : title}
        onMouseEnter={machine && card.show}
        onMouseLeave={machine && card.hide}
      >
        <i className={`ca-labeldot is-${device.color}`} aria-hidden="true" />
        <span className="ca-devbadge-name">{deviceLabel(device.name)}</span>
      </span>
      {card.open && machine && <MachineCard card={card} name={machine.name} device={machine} now={now} />}
    </>
  );
}

/** Whose a teammate's worktree or session is: their name, quieter while the computer that shares it
 *  is away, when what shows is the last it shared. */
export function TeammateBadge({ teammate }: { teammate: Pick<TeammateTag, 'name' | 'offline'> }) {
  return (
    <span className={teammate.offline ? 'ca-devbadge is-teammate is-away' : 'ca-devbadge is-teammate'} title={`${teammate.name}’s, shared with the team${teammate.offline ? ': offline, as last shared' : ''}`}>
      <Icon name="user" size={10} stroke={2} />
      <span className="ca-devbadge-name">{teammate.name}</span>
    </span>
  );
}
