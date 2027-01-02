// The heartbeat at the far end of the main window's status bar (StatusBar.tsx): a trace that beats
// once for every model call on any of your accounts, as tall as what it wrote, in its account's
// color in the Analytics window, and lies flat while nothing asks a model anything (pulse.ts draws
// it; pulse.rs reads it from the token ledger). It ends in a small glow showing this machine's current
// load. A click opens the Analytics window. Resting on it or tabbing to it shows one card with
// the machine's readings, what uses its CPU (CpuBits.tsx), how fast it beats and writes, the last hour's tokens by model, the last
// hour and day, the busiest session (a click on it shows it), and for fun what that writing comes
// to in typists, novels and War and Peace.
//
// It asks for the beats every couple of seconds while the window is shown, which keeps the ledger
// reading calls as they're written (pulse.rs `ask`), and not while it's hidden. The browser
// slides the strip and swells each incoming beat out of the dot (pulse.ts). The page only
// draws on readings, and a flat line needs no animation. With reduced motion asked for,
// the trace moves only as each reading comes.
//
// A machine's card (MachineChip.tsx) has the same line (`PulseLine`) and the same readings
// (`PulseSections`), for this machine or another of yours, asked of it while the card is up
// (`useMachinePulse`).

import { memo, useCallback, useId, Fragment, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { devicePulse, devicePulseCard, pulse as readPulse, pulseCard, showMain } from '../api';
import { agoPhrase, count } from '../format';
import { loadSentence, loadWorst } from '../machineLoad';
import { BEHIND_MS, glow, LINE_W, waveform, moving, novelEvery, percent, place, rate, RUN_FRAMES, RUN_MS, STRIP_W, TRACE_H, typists, warAndPeace, type Placed, type Placing } from '../pulse';
import { errorText } from '../report';
import { money, seriesColor, stacked, tokenCount } from '../spend';
import { moveBy, movesHere, stopped } from '../motion';
import { modelName } from '../start';
import type { DeviceView, Load, Pulse as PulseNow, PulseCard } from '../types';
import { CpuUsers } from './CpuBits';
import { HoverCard, useHoverCard, type HoverCardState } from './HoverCard';
import { LoadTag, OtherMachines, PulseLoad } from './LoadTag';
import { cx, Icon } from './primitives';

/** How often it asks for the beats while the window's shown, and for the card's numbers while
 *  the card's up. */
const ASK_MS = 2_000;
const CARD_MS = 5_000;

interface MachineProps {
  load?: Load | null;
  machines?: readonly DeviceView[];
}

interface Props extends MachineProps {
  /** The accounts in the order the Analytics window colors them. */
  order: string[];
  /** Opens the Analytics window. */
  onOpen: () => void;
}

/** What `read` answers, asked now and every `every` ms while `on`, or why it failed. `read` is
 *  given its answer before, none the first time since `on` came on. */
function useAsked<T>(read: (before: T | null) => Promise<T>, every: number, on: boolean): { value: T | null; error: string | null } {
  const [got, setGot] = useState<{ value: T | null; error: string | null }>({ value: null, error: null });
  useEffect(() => {
    if (!on) return;
    let live = true;
    let asking = false;
    let before: T | null = null;
    const ask = () => {
      // Another machine can take longer to answer than the next ask is away.
      if (asking) return;
      asking = true;
      return read(before)
        .then(
          (value) => {
            before = value;
            if (live) setGot({ value, error: null });
          },
          // The last answer stays, dimmed, and the card says why there's no newer one.
          (e: unknown) => live && setGot((g) => ({ value: g.value, error: errorText(e) })),
        )
        .finally(() => (asking = false));
    };
    void ask();
    const id = window.setInterval(() => void ask(), every);
    return () => {
      live = false;
      window.clearInterval(id);
    };
  }, [read, every, on]);
  return got;
}

/** Whether the window is shown, not hidden behind others or minimized. */
function useShown(): boolean {
  const [shown, setShown] = useState(() => !document.hidden);
  useEffect(() => {
    const on = () => setShown(!document.hidden);
    document.addEventListener('visibilitychange', on);
    return () => document.removeEventListener('visibilitychange', on);
  }, []);
  return shown;
}

/** A reading of the heartbeat, with where its beats go after the reading before. */
const readPlacing = (before: Placing | null) => readPulse().then((p) => place(p, before, Date.now()));

/** A machine's heartbeat and its card's numbers, read while `on`: this one's, or those of the linked
 *  one `device` is the short id of. */
export function useMachinePulse(device: string | null, on: boolean) {
  const beats = useCallback((before: Placing | null) => (device ? devicePulse(device).then((p) => place(p, before, Date.now())) : readPlacing(before)), [device]);
  const hour = useCallback(() => (device ? devicePulseCard(device) : pulseCard()), [device]);
  const { value: now, error } = useAsked(beats, ASK_MS, on);
  const { value: card, error: cardError } = useAsked(hour, CARD_MS, on);
  return { now, card, error: error ?? cardError };
}

export function Pulse({ order, onOpen, load, machines }: Props) {
  const shown = useShown();
  const { value: read, error } = useAsked(readPlacing, ASK_MS, shown);
  const card = useHoverCard();
  if (!read) return load ? <LoadTag load={load} name="This machine" bar others={machines} /> : null;
  const level = load && loadWorst(load);
  const said = `${count(read.perMinute, 'model call')} a minute, ${rate(read.perSecond)} tokens a second`;
  const machine = load ? ` ${loadSentence(load, 'This machine')}` : '';
  return (
    <>
      <button
        type="button"
        ref={(el) => void (card.anchor.current = el)}
        className={cx('ca-quiet', 'ca-pulse', read.perMinute === 0 && 'is-flat', !!error && 'is-stale', level && `is-${level}`)}
        aria-label={`Heartbeat: ${said}.${machine} Show Analytics`}
        onClick={() => {
          card.close();
          onOpen();
        }}
        onMouseEnter={card.show}
        onMouseLeave={card.hide}
        onFocus={(e) => e.currentTarget.matches(':focus-visible') && card.show()}
        onBlur={card.hide}
      >
        <Line beats={read.placed} order={order} runs={shown} lit={!!level} />
      </button>
      {card.open && <PulseCardView card={card} order={order} now={read} error={error} load={load} machines={machines} />}
    </>
  );
}

/** The line of a machine's calls and the dot it ends in, `lit` once its load is known. */
function Line({ beats, order, runs, lit }: TraceProps & { lit: boolean }) {
  return (
    <>
      <Trace beats={beats} order={order} runs={runs} />
      {lit && <Ember beats={beats} runs={runs} />}
    </>
  );
}

/** The heartbeat to look at, where it isn't a button: on a machine's card, whose words say what it
 *  shows. */
export function PulseLine({ now, order, load, stale }: { now: Placing; order: string[]; load?: Load | null; stale: boolean }) {
  return (
    <span className={cx('ca-pulse', stale && 'is-stale', load && `is-${loadWorst(load)}`)} aria-hidden="true">
      <Line beats={now.placed} order={order} runs lit={!!load} />
    </span>
  );
}

/** The dot keeps its size between calls. Only pressure changes its color and spread. */
function Ember({ beats, runs }: Pick<TraceProps, 'beats' | 'runs'>) {
  const halo = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const el = halo.current;
    if (!el || !runs || !movesHere()) return;
    const frames = glow(beats, Date.now() - BEHIND_MS);
    if (!frames.length) return;
    // Keep the run linear so each keyframe lands at the call's time.
    const run = moveBy(el, frames, { duration: RUN_MS, easing: 'linear' });
    run.currentTime = 720;
    return () => stopped(run);
  }, [beats, runs]);
  return (
    <span className="ca-ember" aria-hidden="true">
      <span ref={halo} className="ca-ember-glow" />
      <svg width={TRACE_H} height={TRACE_H}><circle cx={TRACE_H / 2} cy={TRACE_H / 2} /></svg>
    </span>
  );
}

interface TraceProps {
  beats: readonly Placed[];
  order: string[];
  /** Off while the window's hidden: it doesn't move then. */
  runs: boolean;
}

interface InkProps extends Omit<ReturnType<typeof waveform>, 'stops'> {
  stroke: string;
  children?: ReactNode;
}

/** The strip's line in one ink, swelling as SVG plays its frames. An engine can leave those out of
 *  a `<use>`, so each ink draws the line for itself. Each reading's frames are an element of their
 *  own (its `key`): given to the one playing the reading before's, WebKit shows them as far along
 *  as that one had got, mostly its end, until they begin, so beats still behind the dot flashed
 *  beside it at full height. Until a new one begins, the line is its own `d`, as it is now. */
function Ink({ path, frames, duration, stroke, children }: InkProps) {
  const swell = useRef<SVGAnimateElement>(null);
  const values = frames.join(';');
  useLayoutEffect(() => {
    swell.current?.beginElement?.();
  }, [values]);
  return (
    <svg width={STRIP_W} height={TRACE_H} viewBox={`0 0 ${STRIP_W} ${TRACE_H}`}>
      {children}
      <path className="ca-pulse-wave" d={path} stroke={stroke}>
        {duration > 0 && <animate key={values} ref={swell} attributeName="d" begin="indefinite" values={values} dur={`${duration}ms`} fill="freeze" />}
      </path>
    </svg>
  );
}

/** The line and its beats. The beats are drawn on a strip that an animation slides along behind
 *  the trace, from the time the run starts at its right end (`from`) for `RUN_MS`, when it's laid
 *  out again; the page draws again only with a reading, and the board's own updates leave it be.
 *  Its last few pixels, the arm to the dot, are the same line again in the load's color, faded in
 *  over the accounts' by a mask that stays put as both strips slide. */
const Trace = memo(function Trace({ beats, order, runs }: TraceProps) {
  const strip = useRef<HTMLSpanElement>(null);
  const arm = useRef<HTMLSpanElement>(null);
  const [from, setFrom] = useState(() => Date.now() - BEHIND_MS);
  const end = Date.now() - BEHIND_MS;
  const moves = runs && movesHere() && moving(beats, end);
  useLayoutEffect(() => {
    const strips = [strip.current, arm.current].filter((el) => el !== null);
    if (!moves || !strips.length) return;
    const into = Date.now() - BEHIND_MS - from;
    // A run that would have ended, or one laid out before a clock went back, starts again from now,
    // before the page is painted.
    if (into < 0 || into >= RUN_MS) {
      setFrom(Date.now() - BEHIND_MS);
      return;
    }
    const slides = strips.map((el, i) => {
      const run = moveBy(el, RUN_FRAMES, { duration: RUN_MS, easing: 'linear', fill: 'forwards' }, i === 0 ? () => setFrom(Date.now() - BEHIND_MS) : undefined);
      run.currentTime = into;
      return run;
    });
    return () => slides.forEach(stopped);
  }, [moves, from]);
  // Without a run (nothing on it, reduced motion, the window hidden), the strip stands still with
  // its right end now, and is drawn afresh at each reading.
  const origin = moves ? from : end;
  const ink = useId();
  const { stops, ...line } = waveform(beats, origin, end - origin, moves);
  return (
    <span className="ca-pulse-trace" aria-hidden="true" style={{ width: LINE_W, height: TRACE_H }}>
      <span ref={strip} className="ca-pulse-strip">
        <Ink {...line} stroke={`url(#${ink})`}>
          <linearGradient id={ink} gradientUnits="userSpaceOnUse" x1="0" x2={STRIP_W}>
            {stops.map(({ account, x, key }, i) => (
              <stop key={key ?? i} className={key ? 'ca-pulse-beat' : undefined} offset={Math.max(0, Math.min(1, x / STRIP_W))}
                style={{ stopColor: account ? seriesColor(account, order) : 'var(--line-strong)' }} />
            ))}
          </linearGradient>
        </Ink>
      </span>
      <span className="ca-pulse-arm">
        <span ref={arm} className="ca-pulse-strip">
          <Ink {...line} stroke="var(--pulse-color, transparent)" />
        </span>
      </span>
    </span>
  );
}, (a, b) => a.beats === b.beats && a.runs === b.runs && a.order.join('\n') === b.order.join('\n'));

/** What each of the hour's busiest models wrote, and the rest of the hour's tokens as one row, so
 *  the rows come to the hour's total above them. Each bar is in the heartbeat's colors: those of
 *  the accounts that wrote it, or plain for a machine that doesn't say which did. */
function ModelTokens({ card: { models, rest: others, hour: { output: total } }, order }: { card: PulseCard; order: string[] }) {
  const rest = total - models.reduce((sum, m) => sum + m.output, 0);
  const rows = models.map((m) => ({ ...m, name: m.key ? modelName(m.key, []) : 'Unknown model' }));
  if (rest > 0) rows.push({ key: 'The hour’s other models', output: rest, accounts: others, name: 'Other' });
  return (
    <div className="ca-pulse-models ca-hovercard-sec">
      <div className="ca-pulse-heading">
        Tokens by model
        <span className="ca-hovercard-meta">Written in the last hour</span>
      </div>
      {rows.map(({ key, name, output, accounts }) => (
        <Fragment key={key}>
          <span className="ca-pulse-modelname" title={key || undefined}>{name}</span>
          <span className="ca-meter-track" aria-hidden="true" title={accounts.map((a) => `${a.key} ${tokenCount(a.output)}`).join(' · ') || undefined}>
            <span className="ca-meter-fill" style={{ width: `${(100 * output) / total}%` }}>
              {stacked(Object.fromEntries(accounts.map((a) => [a.key, a.output])), order).map(({ account, amount }) => (
                <i key={account} style={{ flexGrow: amount, background: seriesColor(account, order) }} />
              ))}
            </span>
          </span>
          <span className="ca-pulse-tokens" title={`${output.toLocaleString('en-US')} tokens`}>{tokenCount(output)}</span>
          <span className="ca-pulse-share">{percent(output, total)}</span>
        </Fragment>
      ))}
    </div>
  );
}

interface SectionsProps {
  /** The heartbeat as last read; none until it is, or where the machine doesn't say. */
  now: PulseNow | null;
  /** What it says of the last hour and day, once that's read. */
  card: PulseCard | null;
  /** Why there's no newer reading. */
  error: string | null;
  load?: Load | null;
  /** The accounts in the order the Analytics window colors them. */
  order: string[];
  /** On this machine's card, which says what uses its CPU: puts the card away, as a click on one of
   *  its sessions shows it. Another machine's doesn't say. */
  onShowSession?: () => void;
}

/** A machine's readings, what uses its CPU, how fast its calls come and write, and the last hour's
 *  tokens by model. */
export function PulseSections({ now: p, card: c, error, load, order, onShowSession }: SectionsProps) {
  return (
    <>
      {load && <PulseLoad load={load} network={p?.network} />}
      {onShowSession && <CpuUsers onShow={onShowSession} />}
      <div className={cx('ca-pulse-model', load && 'ca-hovercard-sec')}>
        <div className="ca-pulse-heading">
          <Icon name="activity-heartbeat" size={16} />Model usage
          {p && <span className="ca-hovercard-meta">Last minute</span>}
        </div>
        {p && (
          <div className="ca-pulse-rates">
            <span><strong>{p.perMinute.toLocaleString('en-US')}</strong> calls/min</span>
            <span><strong>{rate(p.perSecond)}</strong> tokens/s</span>
          </div>
        )}
        {p?.perMinute === 0 && <p className="ca-hovercard-meta">Flatline · {p.lastAt ? `No model calls in the last minute. The last was ${agoPhrase(p.lastAt, Date.now())}.` : 'No model calls yet.'}</p>}
        {error && (p ? <p className="ca-hovercard-error">Couldn’t read the heartbeat. {error}</p> : <p className="ca-hovercard-meta">{error}</p>)}
        {c ? (
          <div className="ca-pulse-hour">
            <span className="ca-hovercard-meta">Last hour</span>
            <span>{count(c.hour.calls, 'call')} · {count(c.hour.sessions, 'session')} · {tokenCount(c.hour.output)} tokens written</span>
          </div>
        ) : !error && <p className="ca-hovercard-meta">Reading…</p>}
      </div>
      {!!c?.models.length && <ModelTokens card={c} order={order} />}
    </>
  );
}

interface CardProps extends MachineProps {
  card: HoverCardState;
  order: string[];
  now: PulseNow;
  error: string | null;
}

/** The card over the heartbeat, reading the last hour and day while it's up. */
function PulseCardView({ card, order, now: p, error, load, machines }: CardProps) {
  const { value: c, error: cardError } = useAsked(pulseCard, CARD_MS, true);
  const at = Date.now();
  const busiest = c?.busiest;
  const people = typists(p.perSecond);
  const novel = novelEvery(p.perSecond);
  const tolstoy = c ? warAndPeace(c.day.output) : null;
  return (
    <HoverCard card={card} label={load ? 'Heartbeat and machine load' : 'Heartbeat'} className="ca-pulsecard">
      <PulseSections now={p} card={c} error={error ?? cardError} load={load} order={order} onShowSession={card.close} />
      <details className="ca-pulse-more">
        <summary>More details</summary>
        {load && <OtherMachines load={load} others={machines} />}
        <p className="ca-hovercard-meta">Each beat is a model call, colored by account and sized by tokens written.</p>
        {c && (
          <dl className="ca-pulsecard-rows">
            <dt>Busiest minute</dt>
            <dd>{rate(c.peakPerSecond)} a second, in the last hour</dd>
            {c.hour.prompt > 0 && (
              <>
                <dt>From cache</dt>
                <dd>{percent(c.hour.cacheRead, c.hour.prompt)} of what the hour’s prompts sent</dd>
              </>
            )}
            <dt>At API prices</dt>
            <dd title={c.day.unpriced > 0 ? `Leaves out ${tokenCount(c.day.unpriced)} tokens of models with no price` : undefined}>
              {money(c.hour.api)} the last hour, {money(c.day.api)} the last day
            </dd>
            {busiest?.title && (
              <>
                <dt>Busiest now</dt>
                <dd>
                  <button
                    type="button"
                    className="ca-pulsecard-session"
                    title="Show it"
                    onClick={() => {
                      card.close();
                      // The main window is told what to show as another window would tell it.
                      void showMain({ kind: 'session', laneId: '', key: busiest.key });
                    }}
                  >
                    {busiest.title}
                  </button>{' '}
                  <span className="ca-pulsecard-aside">{tokenCount(busiest.output)} in 10 minutes</span>
                </dd>
              </>
            )}
          </dl>
        )}
        {(people > 0 || tolstoy) && (
          <div className="ca-hovercard-sec">
            <p className="ca-label">For fun</p>
            {people > 0 && <p>As fast as {people === 1 ? 'one person' : `${people.toLocaleString('en-US')} people`} typing flat out</p>}
            {novel && <p>A novel every {novel}</p>}
            {tolstoy && <p>The last day amounts to {tolstoy}</p>}
          </div>
        )}
        <p className="ca-hovercard-meta ca-pulsecard-foot">{p.asOf ? `Read ${agoPhrase(p.asOf, at)}. ` : ''}Click the heartbeat for Analytics.</p>
      </details>
    </HoverCard>
  );
}
