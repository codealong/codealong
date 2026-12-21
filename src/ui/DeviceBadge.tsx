// Which of your other devices something is on: a colored square and the device's name in a
// neutral chip, as labels are drawn, since the color names a device, not a status. This device's
// own worktrees and sessions carry none, so the usual case stays quiet. A teammate's carry whose
// they are the same way (`TeammateBadge`), with a person where a device has its color.

import { deviceLabel } from '../devices';
import { agoPhrase } from '../format';
import type { DeviceTag, TeammateTag } from '../types';
import { Icon } from './primitives';

interface DeviceBadgeProps {
  device: Pick<DeviceTag, 'name' | 'color' | 'online' | 'lastSeen'>;
  now: number;
  /** The whole name, after "On", as a panel shows it; rows show the short one. */
  full?: boolean;
}

export function DeviceBadge({ device, now, full }: DeviceBadgeProps) {
  const away = !device.online;
  const title = `On ${device.name}${away ? (device.lastSeen ? `, away: as of ${agoPhrase(device.lastSeen, now)}` : ', away') : ''}`;
  return (
    <span className={away ? 'ca-devbadge is-away' : 'ca-devbadge'} title={title}>
      <i className={`ca-labeldot is-${device.color}`} aria-hidden="true" />
      <span className="ca-devbadge-name">{full ? `On ${device.name}` : deviceLabel(device.name)}</span>
    </span>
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
