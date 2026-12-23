// Your machines in the sidebar, whichever view shows, once one is linked (Settings › Devices): this
// one, then the others in the order Settings has them, each with its color, its name and whether
// it's online. On the sidebar folded to its rail, the others alone, as a computer with its color and
// that at its corners: this one is always online. Resting on one or clicking it shows the card its
// chip in a session's header has (MachineChip.tsx): how it's connected or when it was last seen, how
// busy it is, and its screen. They narrow nothing: which machines a list shows is in its View menu
// (ViewFilters.tsx). Linked phones and tablets aren't among them, since they run no sessions.

import { deviceLabel } from '../devices';
import type { DevicesView, DeviceView, Load } from '../types';
import { LoadTag } from './LoadTag';
import { MachineButton, MachineDetails } from './MachineChip';
import { cx, Icon } from './primitives';

export interface SideMachinesProps {
  devices: DevicesView | null;
  /** How busy this machine is, once it's been read. */
  load?: Load | null;
}

/** Whether a machine is online: a dot, filled while it is. */
function Presence({ online }: { online: boolean }) {
  return <i className={cx('ca-sidemachine-dot', online && 'is-online')} aria-hidden="true" />;
}

export function SideMachines({ devices, load, now, rail = false }: SideMachinesProps & { now: number; rail?: boolean }) {
  if (!devices?.enabled || devices.devices.length === 0) return null;
  const others = devices.devices.map((d) => <Machine key={d.key} device={d} now={now} rail={rail} />);
  if (rail) {
    return (
      <>
        <span className="ca-rail-sep" aria-hidden="true" />
        {others}
      </>
    );
  }
  const name = devices.me.name || 'This machine';
  return (
    <>
      <div className="ca-label ca-side-label">Machines</div>
      <MachineButton name={name} label={`${name}, this machine, online`} className="ca-nav ca-sidemachine" beside details={() => <Here name={name} load={load} />}>
        <Icon name="device-desktop" size={14} />
        <span className="ca-nav-label">{deviceLabel(name)}</span>
        {devices.me.name && <span className="ca-nav-note">This machine</span>}
        <Presence online />
      </MachineButton>
      {others}
    </>
  );
}

/** Another of your machines. */
function Machine({ device: d, now, rail }: { device: DeviceView; now: number; rail: boolean }) {
  const color = <i className={cx('ca-labeldot', `is-${d.color}`, rail ? 'ca-sidemachine-color' : 'ca-sidemachine-lead')} aria-hidden="true" />;
  return (
    <MachineButton
      name={d.name}
      label={`${d.name}, ${d.online ? 'online' : 'offline'}`}
      className={cx(rail ? 'ca-rail-btn' : 'ca-nav', 'ca-sidemachine', !d.online && 'is-offline')}
      beside
      details={(focus, close) => <MachineDetails device={d} now={now} focus={focus} onShown={close} />}
    >
      {rail ? (
        <span className="ca-sidemachine-icon">
          <Icon name="device-desktop" size={18} />
          {color}
          <Presence online={d.online} />
        </span>
      ) : (
        <>
          {color}
          <span className="ca-nav-label">{deviceLabel(d.name)}</span>
          {!d.online && <span className="ca-sidemachine-word">Offline</span>}
          <Presence online={d.online} />
        </>
      )}
    </MachineButton>
  );
}

/** This machine's card. */
function Here({ name, load }: { name: string; load?: Load | null }) {
  return (
    <>
      <div className="ca-hovercard-head">
        <span className="ca-machinecard-name">{name}</span>
        {load && <LoadTag load={load} name={name} plain />}
      </div>
      <p className="ca-hovercard-meta">This machine</p>
    </>
  );
}
