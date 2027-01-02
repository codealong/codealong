// The machine a session is on, when that's another of yours, among its header's tools
// (SessionHeader.tsx): its color and its whole name, where a row's badge has the short one
// (DeviceBadge.tsx), as this has in a card (`short`), whose title needs the room. Away, it says so,
// its square hollow. Resting the pointer on it, or a click, shows the machine's card.
//
// The card (`MachineCard`, a HoverCard.tsx) is one wherever a machine is named: here, on the chips
// of rows and worktree headings (DeviceBadge.tsx) and in the sidebar (SideMachines.tsx), where this
// machine has one too. It says whether the machine is connected, has a button for its screen in
// macOS's Screen Sharing, which brings up the window already open on it, else opens one
// (screens.rs), and shows its heartbeat: the status bar's line and readings (Pulse.tsx), asked of
// the machine itself every couple of seconds while the card is up. What went wrong with its screen
// is said on the card, since not every window that shows a session has toasts (report.ts
// `WindowReport`). A machine whose Codealong is from before it could answer says to update it, and
// one that's away shows only when it was last seen.

import { createContext, useContext, useMemo, useState, type ReactNode } from 'react';
import { openScreen } from '../api';
import { connectionWords, deviceLabel, screenUnavailable } from '../devices';
import { platform } from '../platform';
import { errorText } from '../report';
import type { DevicesView, DeviceView, Load, Usage } from '../types';
import { HoverCard, useHoverCard, type HoverCardState } from './HoverCard';
import { Button, cx } from './primitives';
import { PulseLine, PulseSections, useMachinePulse } from './Pulse';

/** What a button for a machine's screen does, for its tooltip. */
export const screenTitle = (name: string): string => `Shows ${name}’s screen in Screen Sharing: the window already open on it, or a new one`;

/** Your linked machines, for a chip that has only a machine's tag to show its card, and the accounts
 *  in the order the Analytics window colors them. None in a window with no room for the card, whose
 *  chips keep a tooltip. */
export const YourMachines = createContext<{ devices: readonly DeviceView[]; order: string[] } | null>(null);

export function MachinesShown({ devices, usage, children }: { devices: DevicesView | null; usage: readonly Usage[] | undefined; children: ReactNode }) {
  const linked = devices?.enabled ? devices.devices : null;
  const shown = useMemo(() => ({ devices: linked ?? [], order: (usage ?? []).map((u) => u.account) }), [linked, usage]);
  return <YourMachines.Provider value={shown}>{children}</YourMachines.Provider>;
}

export function MachineChip({ device: d, now, short = false }: { device: DeviceView; now: number; short?: boolean }) {
  return (
    <MachineButton name={d.name} device={d} now={now} label={`On ${d.name}${d.online ? '' : ', away'}`} className={cx('ca-devbadge is-button', !d.online && 'is-away')}>
      <i className={`ca-labeldot is-${d.color}`} aria-hidden="true" />
      <span className="ca-devbadge-name">{short ? deviceLabel(d.name) : d.name}</span>
      {!d.online && <span className="ca-devbadge-away">away</span>}
    </MachineButton>
  );
}

interface MachineProps {
  /** The machine's, which its card is called by. */
  name: string;
  /** Null for this machine, whose `load` is the board's. */
  device: DeviceView | null;
  load?: Load | null;
  now: number;
  /** The card goes to its right, not under it: the sidebar's, whose next rows it would cover. */
  beside?: boolean;
}

interface MachineButtonProps extends MachineProps {
  /** What a reader hears of the button. */
  label: string;
  className: string;
  children: ReactNode;
}

/** A machine as a button with its card, which resting the pointer on it or a click shows, and
 *  another click puts away. */
export function MachineButton({ label, className, children, ...machine }: MachineButtonProps) {
  const card = useHoverCard();
  // Opened from the keyboard, its button takes the focus: a key on the chip would close it.
  const [byKey, setByKey] = useState(false);
  return (
    <>
      <button
        type="button"
        ref={(el) => void (card.anchor.current = el)}
        className={cx(className, card.open && 'is-open')}
        aria-haspopup="dialog"
        aria-expanded={card.open}
        aria-label={label}
        onMouseEnter={() => {
          // One the pointer opens leaves the focus where you're typing, however the last opened.
          setByKey(false);
          card.show();
        }}
        onMouseLeave={card.hide}
        onClick={(e) => {
          setByKey(e.detail === 0);
          if (card.open && card.held()) card.close();
          else card.pin();
        }}
      >
        {children}
      </button>
      {card.open && <MachineCard card={card} focus={byKey} {...machine} />}
    </>
  );
}

/** A machine's card, for what renders it only while `card.open`. `focus` when it was opened from
 *  the keyboard. */
export function MachineCard({ card, focus = false, name, device: d, load = d?.load, now, beside }: MachineProps & { card: HoverCardState; focus?: boolean }) {
  const up = !d || d.online;
  const pulse = useMachinePulse(d?.short ?? null, up);
  const known = useContext(YourMachines)?.order ?? [];
  // Its own accounts after this machine's: one both have keeps its color.
  const order = known.concat((d?.usage ?? []).map((u) => u.account).filter((a) => !known.includes(a)));
  return (
    <HoverCard card={card} label={name} className={cx('ca-machinecard', up ? 'ca-pulsecard' : 'is-away')} beside={beside}>
      <div className="ca-hovercard-head">
        {d && <i className={`ca-labeldot is-${d.color}`} aria-hidden="true" />}
        <span className="ca-machinecard-name">{name}</span>
        {up && pulse.now && <PulseLine now={pulse.now} order={order} load={load} stale={!!pulse.error} />}
      </div>
      <p className="ca-hovercard-meta">{d ? connectionWords(d, now) : 'This machine'}</p>
      {!up && <p className="ca-hovercard-meta">Codealong keeps looking for it, and connects by itself.</p>}
      {/* Screen Sharing is macOS's own app. */}
      {d && platform() === 'mac' && <Screen device={d} focus={focus} onShown={card.close} />}
      {up && <PulseSections {...pulse} load={load} order={order} onShowSession={d ? undefined : card.close} />}
    </HoverCard>
  );
}

/** The button for another machine's screen, or why it has none. */
function Screen({ device: d, focus, onShown }: { device: DeviceView; focus: boolean; onShown: () => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const unavailable = screenUnavailable(d);
  const open = async () => {
    if (!d.screen) return;
    setBusy(true);
    setError(null);
    try {
      await openScreen(d.name, d.screen);
      onShown();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      {unavailable ? (
        d.online && <p className="ca-hovercard-meta">{unavailable}</p>
      ) : (
        <Button size="sm" icon="screen-share" className="ca-machinecard-screen" autoFocus={focus} disabled={busy} title={screenTitle(d.name)} onClick={() => void open()}>
          {busy ? 'Opening…' : 'Open screen sharing'}
        </Button>
      )}
      {error && (
        <p className="ca-hovercard-error" role="alert">
          {error}
        </p>
      )}
    </>
  );
}
