// How busy a machine is, in a word and a colored dot (src/machineLoad.ts): on each linked
// machine's card in Settings › Devices, and beside each machine in the quick panel's machine menu.
// Until the first heartbeat reading, the bar ends in a gauge, amber while the machine is busy or its disk
// getting full, and words in the alert's colors while it's strained ("Machine strained", so it
// isn't taken for a plan's usage) or its disk almost full. Resting the pointer on that, or a Tab
// to it, shows a card (HoverCard.tsx): what its level means, how full its CPUs, memory and disk
// are as bars, and how busy your other machines are, for choosing where to start something. The
// others have their numbers in a tooltip (`plain`): a card in the menu would cover the rows you
// pick from, and Settings is a dialog, drawn over the cards.

import { chordSigns } from '../platform';
import { byteRate, CALMER_CHORD, LOAD_WORDS, loadAlert, loadHead, loadMeters, loadSays, loadSentence, loadSummary, loadWorst, meterNote, type LoadMeter } from '../machineLoad';
import type { DeviceView, Load, PulseNetwork } from '../types';
import { HoverCard, useHoverCard } from './HoverCard';
import { cx, Icon } from './primitives';

interface LoadTagProps {
  load: Load;
  name: string;
  /** The usage bar's look: an alert's tag that names the machine. */
  bar?: boolean;
  /** A tooltip, not a card. */
  plain?: boolean;
  /** Your other machines, for this machine's card to say how busy each is. */
  others?: readonly DeviceView[];
}

export function LoadTag({ load, name, bar, plain, others }: LoadTagProps) {
  const card = useHoverCard();
  const alert = bar ? loadAlert(load) : null;
  return (
    <>
      <span
        ref={(el) => void (card.anchor.current = el)}
        className={cx('ca-load', `is-${bar ? loadWorst(load) : load.level}`, bar && 'is-bar', bar && !alert && 'ca-quiet is-quiet')}
        title={plain ? loadSentence(load, name) : undefined}
        // Its card opens from the keyboard too, as the usage bar's chips do: on a Tab to it.
        tabIndex={plain ? undefined : 0}
        aria-label={plain ? undefined : loadSentence(load, name)}
        onMouseEnter={plain ? undefined : card.show}
        onMouseLeave={plain ? undefined : card.hide}
        onFocus={plain ? undefined : (e) => e.currentTarget.matches(':focus-visible') && card.show()}
        onBlur={plain ? undefined : card.hide}
      >
        {bar ? <Icon name="gauge" size={alert ? 13 : 14} /> : <i className="ca-load-dot" aria-hidden="true" />}
        {bar ? alert : LOAD_WORDS[load.level]}
      </span>
      {card.open && (
        <HoverCard card={card} label={`${name}: ${load.level}`} className="ca-loadcard">
          <LoadDetails load={load} name={name} others={others} />
        </HoverCard>
      )}
    </>
  );
}

function LoadDetails({ load, name, others }: Pick<LoadTagProps, 'load' | 'name' | 'others'>) {
  return (
    <>
      <div className="ca-hovercard-head">
        <span className={cx('ca-load', `is-${loadWorst(load)}`)}>
          <i className="ca-load-dot" aria-hidden="true" />
        </span>
        <span className="ca-loadcard-title">{loadHead(load, name)}</span>
      </div>
      <p className="ca-hovercard-meta">{loadSays(load)}</p>
      <LoadBars load={load} />
      <OtherMachines load={load} others={others} />
    </>
  );
}

/** The heartbeat shares the load card's bars. Leave the longer explanation on the bar
 *  itself for a pointer or a screen reader, and show the cause of a warning above the bars.
 *  The network has numbers alone, with no bar and no part in the level: nothing says how fast the
 *  connection could go. */
export function PulseLoad({ load, network }: { load: Load; network?: PulseNetwork }) {
  const level = loadWorst(load);
  const label = load.level !== 'strained' && load.disk?.level === 'strained' ? 'Disk almost full' : LOAD_WORDS[level];
  return (
    <div className="ca-pulse-load">
      <div className="ca-pulse-heading">
        <Icon name="gauge" size={16} />Machine load
        <span className={cx('ca-load', `is-${level}`)}><i className="ca-load-dot" aria-hidden="true" />{label}</span>
      </div>
      <p className="ca-hovercard-meta">{loadSummary(load)}</p>
      <LoadBars load={load} compact />
      {network && (
        <div className="ca-pulse-network" title="What this machine receives and sends over Wi-Fi and Ethernet, over the last ten seconds">
          <span className="ca-loadbar-label">Network</span>
          <span><strong>{byteRate(network.received)}</strong> down</span>
          <span><strong>{byteRate(network.sent)}</strong> up</span>
        </div>
      )}
    </div>
  );
}

function LoadBars({ load, compact }: { load: Load; compact?: boolean }) {
  return (
    <div className="ca-loadcard-meters">
      {loadMeters(load).map((m) => (
        <LoadBar key={m.key} meter={m} compact={compact ? meterNote(m, load) : undefined} />
      ))}
    </div>
  );
}

export function OtherMachines({ load, others }: Pick<LoadTagProps, 'load' | 'others'>) {
  const listed = others ?? [];
  const calmOne = load.level === 'strained' && listed.some((d) => d.online && d.remoteControl && d.load?.level === 'calm');
  return (
    <>
      {listed.length > 0 && (
        <div className="ca-hovercard-sec">
          <span className="ca-label">Your other machines</span>
          {listed.map((d) => (
            <div key={d.key} className="ca-loadcard-machine">
              <i className={`ca-labeldot is-${d.color}`} aria-hidden="true" />
              <span className="ca-loadcard-name">{d.name}</span>
              {d.online && d.load ? (
                <LoadTag load={d.load} name={d.name} plain />
              ) : (
                <span className="ca-hovercard-meta">{d.online ? 'No reading yet' : 'Away'}</span>
              )}
            </div>
          ))}
          {calmOne && <p className="ca-hovercard-meta">The quick panel offers a calm one that has the repo you start in: {chordSigns(CALMER_CHORD)} there.</p>}
        </div>
      )}
      <p className="ca-hovercard-meta">Read every half a minute: the CPUs over the last five minutes, memory and disk as they are then.</p>
    </>
  );
}

const SEVERITY: Record<LoadMeter['level'], string> = { calm: 'is-normal', busy: 'is-warning', strained: 'is-critical' };

/** One of the card's bars, in the usage meters' track and colors (StatusBar.css), with what it
 *  says in words under it. */
function LoadBar({ meter: m, compact }: { meter: LoadMeter; compact?: string }) {
  return (
    <div className={cx('ca-loadbar', 'ca-meter', SEVERITY[m.level])} data-meter={m.key} title={compact ? m.detail : undefined}>
      <span className="ca-loadbar-label">{m.label}</span>
      {m.fill === null ? (
        <span />
      ) : (
        <span className="ca-meter-track" role="meter" aria-label={`${m.label}: ${m.detail}`} aria-valuenow={Math.round(m.fill)} aria-valuemin={0} aria-valuemax={100}>
          <span className="ca-meter-fill" style={{ width: `${Math.min(100, Math.max(0, m.fill))}%` }} />
        </span>
      )}
      <span className="ca-meter-value">{m.value}</span>
      <span className="ca-loadbar-detail">{compact ?? m.detail}</span>
    </div>
  );
}
