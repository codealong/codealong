// The machine a session is on, when that's another of yours, among its header's tools
// (SessionHeader.tsx): its color and its whole name, where a row's badge has the short one
// (DeviceBadge.tsx), as this has in a card (`short`), whose title needs the room. Away, it says so,
// its square hollow. Resting the pointer on it, or a click, shows a card (HoverCard.tsx): whether
// it's connected, how busy it is, and a button for its screen in macOS's Screen Sharing, which
// brings up the window already open on it, else opens one (screens.rs). What went wrong is said on
// the card, since not every window that shows a session has toasts (report.ts `WindowReport`).
// The sidebar's machines (SideMachines.tsx) open the same card (`MachineButton`, `MachineDetails`).

import { useState, type ReactNode } from 'react';
import { openScreen } from '../api';
import { connectionWords, deviceLabel, screenUnavailable } from '../devices';
import { platform } from '../platform';
import { errorText } from '../report';
import type { DeviceView } from '../types';
import { HoverCard, useHoverCard } from './HoverCard';
import { LoadTag } from './LoadTag';
import { Button, cx } from './primitives';

/** What a button for a machine's screen does, for its tooltip. */
export const screenTitle = (name: string): string => `Shows ${name}’s screen in Screen Sharing: the window already open on it, or a new one`;

export function MachineChip({ device: d, now, short = false }: { device: DeviceView; now: number; short?: boolean }) {
  return (
    <MachineButton name={d.name} label={`On ${d.name}${d.online ? '' : ', away'}`} className={cx('ca-devbadge is-button', !d.online && 'is-away')} details={(focus, close) => <MachineDetails device={d} now={now} focus={focus} onShown={close} />}>
      <i className={`ca-labeldot is-${d.color}`} aria-hidden="true" />
      <span className="ca-devbadge-name">{short ? deviceLabel(d.name) : d.name}</span>
      {!d.online && <span className="ca-devbadge-away">away</span>}
    </MachineButton>
  );
}

interface MachineButtonProps {
  /** The machine's, which its card is called by. */
  name: string;
  /** What a reader hears of the button. */
  label: string;
  className: string;
  /** The card goes to its right, not under it: the sidebar's, whose next rows it would cover. */
  beside?: boolean;
  /** What the card says: `focus` when it was opened from the keyboard, `close` to put it away. */
  details: (focus: boolean, close: () => void) => ReactNode;
  children: ReactNode;
}

/** A machine as a button with its card, which resting the pointer on it or a click shows, and
 *  another click puts away. */
export function MachineButton({ name, label, className, beside, details, children }: MachineButtonProps) {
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
      {card.open && (
        <HoverCard card={card} label={name} className="ca-machinecard" beside={beside}>
          {details(byKey, card.close)}
        </HoverCard>
      )}
    </>
  );
}

/** What a linked machine's card says: whether it's connected, how busy it is, and its screen. */
export function MachineDetails({ device: d, now, focus, onShown }: { device: DeviceView; now: number; focus: boolean; onShown: () => void }) {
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
      <div className="ca-hovercard-head">
        <i className={`ca-labeldot is-${d.color}`} aria-hidden="true" />
        <span className="ca-machinecard-name">{d.name}</span>
        {d.load && <LoadTag load={d.load} name={d.name} plain />}
      </div>
      <p className="ca-hovercard-meta">{connectionWords(d, now)}</p>
      {!d.online && <p className="ca-hovercard-meta">Codealong keeps looking for it, and connects by itself.</p>}
      {/* Screen Sharing is macOS's own app. */}
      {platform() === 'mac' &&
        (unavailable ? (
          d.online && <p className="ca-hovercard-meta">{unavailable}</p>
        ) : (
          <Button size="sm" icon="screen-share" className="ca-machinecard-screen" autoFocus={focus} disabled={busy} title={screenTitle(d.name)} onClick={() => void open()}>
            {busy ? 'Opening…' : 'Open screen sharing'}
          </Button>
        ))}
      {error && (
        <p className="ca-hovercard-error" role="alert">
          {error}
        </p>
      )}
    </>
  );
}
