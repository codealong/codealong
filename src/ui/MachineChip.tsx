// The machine a session is on, when that's another of yours, among its header's tools
// (SessionHeader.tsx): its color and its whole name, where a row's badge has the short one
// (DeviceBadge.tsx). Resting the pointer on it, or a click, shows a card (HoverCard.tsx): whether
// it's connected, how busy it is, and a button for its screen in macOS's Screen Sharing, which
// brings up the window already open on it, else opens one (screens.rs). What went wrong is said on
// the card, since not every window that shows a session has toasts (report.ts `WindowReport`).

import { useState } from 'react';
import { openScreen } from '../api';
import { connectionWords, screenUnavailable } from '../devices';
import { platform } from '../platform';
import { errorText } from '../report';
import type { DeviceView } from '../types';
import { HoverCard, useHoverCard } from './HoverCard';
import { LoadTag } from './LoadTag';
import { Button, cx } from './primitives';

/** What a button for a machine's screen does, for its tooltip. */
export const screenTitle = (name: string): string => `Shows ${name}’s screen in Screen Sharing: the window already open on it, or a new one`;

export function MachineChip({ device: d, now }: { device: DeviceView; now: number }) {
  const card = useHoverCard();
  // Opened from the keyboard, its button takes the focus: a key on the chip would close it.
  const [byKey, setByKey] = useState(false);
  return (
    <>
      <button
        type="button"
        ref={(el) => void (card.anchor.current = el)}
        className={cx('ca-devbadge is-button', !d.online && 'is-away', card.open && 'is-open')}
        aria-haspopup="dialog"
        aria-expanded={card.open}
        aria-label={`On ${d.name}`}
        onMouseEnter={card.show}
        onMouseLeave={card.hide}
        onClick={(e) => {
          setByKey(e.detail === 0);
          if (card.open && card.held()) card.close();
          else card.pin();
        }}
      >
        <i className={`ca-labeldot is-${d.color}`} aria-hidden="true" />
        <span className="ca-devbadge-name">{d.name}</span>
      </button>
      {card.open && (
        <HoverCard card={card} label={d.name} className="ca-machinecard">
          <MachineDetails device={d} now={now} focus={byKey} onShown={card.close} />
        </HoverCard>
      )}
    </>
  );
}

function MachineDetails({ device: d, now, focus, onShown }: { device: DeviceView; now: number; focus: boolean; onShown: () => void }) {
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
