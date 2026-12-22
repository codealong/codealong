// The heartbeat at the far end of the main window's status bar (StatusBar.tsx): a trace that beats
// once for every model call on any of your accounts, as tall as what it wrote, in its account's
// color in the Analytics window, and lies flat while nothing asks a model anything (pulse.ts draws
// it; pulse.rs reads it from the token ledger). It ends in a small glow showing this machine's current
// load. A click opens the Analytics window. Resting on it or tabbing to it shows one card with
// the machine's readings, how fast it beats and writes, the last hour and day, the busiest
// session and models (a click on the session shows it), and for fun what that writing comes to in
// typists, novels and War and Peace.
//
// It's an experiment (`[experimental] heartbeat`, Settings › Experimental), off as a new
// config.toml has it: the engine then answers that it's off (pulse.rs `answer`), the gauge stays, and
// it's asked again only now and then, to show soon after it's turned on.
//
// It asks for the beats every couple of seconds while the window is shown, which keeps the ledger
// reading calls as they're written (pulse.rs `ask`), and not while it's hidden. The browser
// slides the strip and swells each incoming beat out of the dot (pulse.ts). The page only
// draws on readings, and a flat line needs no animation. With reduced motion asked for,
// the trace moves only as each reading comes.

import { memo, useId, Fragment, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { pulse as readPulse, pulseCard, showMain } from '../api';
import { agoPhrase, count } from '../format';
import { loadSentence, loadWorst } from '../machineLoad';
import { BEHIND_MS, glow, LINE_W, waveform, moving, novelEvery, percent, place, rate, RUN_FRAMES, RUN_MS, STRIP_W, TRACE_H, typists, warAndPeace, type Placed, type Placing } from '../pulse';
import { money, seriesColor, tokenCount } from '../spend';
import type { DeviceView, Load, PulsePlan, Pulse as PulseNow } from '../types';
import { HoverCard, useHoverCard, type HoverCardState } from './HoverCard';
import { LoadTag, OtherMachines, PulseLoad } from './LoadTag';
import { cx, Icon } from './primitives';

/** How often it asks for the beats while the window's shown, and for the card's numbers while
 *  the card's up. */
const ASK_MS = 2_000;
const CARD_MS = 5_000;
/** How often it asks while the heartbeat's turned off. */
const OFF_ASK_MS = 15_000;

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
    let before: T | null = null;
    const ask = () =>
      read(before).then(
        (value) => {
          before = value;
          if (live) setGot({ value, error: null });
        },
        // The last answer stays, dimmed, and the card says why there's no newer one.
        (e: unknown) => live && setGot((g) => ({ value: g.value, error: String(e) })),
      );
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

const stillAsked = () => !!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
/** Whether the page can have the window system move the trace: a test's page can't. */
const canRun = () => typeof Element.prototype.animate === 'function';

/** A reading of the heartbeat, with where its beats go after the reading before. */
const readPlacing = (before: Placing | null) => readPulse().then((p) => place(p, before, Date.now()));

export function Pulse({ order, onOpen, load, machines }: Props) {
  const shown = useShown();
  const [every, setEvery] = useState(ASK_MS);
  const { value: read, error } = useAsked(readPlacing, every, shown);
  const wants = read && !read.on ? OFF_ASK_MS : ASK_MS;
  if (wants !== every) setEvery(wants);
  const card = useHoverCard();
  if (!read?.on) return load ? <LoadTag load={load} name="This machine" bar others={machines} /> : null;
  const level = load && loadWorst(load);
  const said = `${count(read.perMinute, 'model call')} a minute, ${rate(read.perSecond)} tokens a second`;
  const machine = load ? ` ${loadSentence(load, 'This machine')}` : '';
  return (
    <>
      <button
        type="button"
        ref={(el) => void (card.anchor.current = el)}
        className={cx('ca-pulse', read.perMinute === 0 && 'is-flat', !!error && 'is-stale', level && `is-${level}`)}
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
        <Trace beats={read.placed} order={order} runs={shown} />
        {level && <Ember beats={read.placed} runs={shown} />}
      </button>
      {card.open && <PulseCardView order={order} card={card} now={read} error={error} load={load} machines={machines} />}
    </>
  );
}

/** The dot keeps its size between calls. Only pressure changes its color and spread. */
function Ember({ beats, runs }: Pick<TraceProps, 'beats' | 'runs'>) {
  const halo = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const el = halo.current;
    if (!el || !runs || !canRun() || stillAsked()) return;
    const frames = glow(beats, Date.now() - BEHIND_MS);
    if (!frames.length) return;
    // Keep the run linear so each keyframe lands at the call's time.
    const run = el.animate(frames, { duration: RUN_MS, easing: 'linear' });
    run.currentTime = 720;
    return () => run.cancel();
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

interface LineProps extends Omit<ReturnType<typeof waveform>, 'stops'> {
  stroke: string;
  children?: ReactNode;
}

/** The strip's line in one ink, swelling as SVG plays its frames. An engine can leave those out of
 *  a `<use>`, so each ink draws the line for itself. */
function Line({ path, frames, duration, stroke, children }: LineProps) {
  const swell = useRef<SVGAnimateElement>(null);
  const values = frames.join(';');
  useLayoutEffect(() => {
    swell.current?.beginElement?.();
  }, [values]);
  return (
    <svg width={STRIP_W} height={TRACE_H} viewBox={`0 0 ${STRIP_W} ${TRACE_H}`}>
      {children}
      <path className="ca-pulse-wave" d={path} stroke={stroke}>
        {duration > 0 && <animate ref={swell} attributeName="d" begin="indefinite" values={values} dur={`${duration}ms`} fill="freeze" />}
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
  const moves = runs && canRun() && !stillAsked() && moving(beats, end);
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
    const slides = strips.map((el) => {
      const run = el.animate(RUN_FRAMES, { duration: RUN_MS, easing: 'linear', fill: 'forwards' });
      run.currentTime = into;
      return run;
    });
    slides[0].onfinish = () => setFrom(Date.now() - BEHIND_MS);
    return () => slides.forEach((run) => run.cancel());
  }, [moves, from]);
  // Without a run (nothing on it, reduced motion, the window hidden), the strip stands still with
  // its right end now, and is drawn afresh at each reading.
  const origin = moves ? from : end;
  const ink = useId();
  const { stops, ...line } = waveform(beats, origin, end - origin, moves);
  return (
    <span className="ca-pulse-trace" aria-hidden="true" style={{ width: LINE_W, height: TRACE_H }}>
      <span ref={strip} className="ca-pulse-strip">
        <Line {...line} stroke={`url(#${ink})`}>
          <linearGradient id={ink} gradientUnits="userSpaceOnUse" x1="0" x2={STRIP_W}>
            {stops.map(({ account, x, key }, i) => (
              <stop key={key ?? i} className={key ? 'ca-pulse-beat' : undefined} offset={Math.max(0, Math.min(1, x / STRIP_W))}
                style={{ stopColor: account ? seriesColor(account, order) : 'var(--line-strong)' }} />
            ))}
          </linearGradient>
        </Line>
      </span>
      <span className="ca-pulse-arm">
        <span ref={arm} className="ca-pulse-strip">
          <Line {...line} stroke="var(--pulse-color, transparent)" />
        </span>
      </span>
    </span>
  );
}, (a, b) => a.beats === b.beats && a.runs === b.runs && a.order.join('\n') === b.order.join('\n'));

/** Changes in the five-hour allowance, never the totals already shown on the account chips. */
function RecentPlans({ plans, order }: { plans: PulsePlan[]; order: string[] }) {
  const scale = Math.max(4, ...plans.flatMap((p) => p.bars.map((v) => v ?? 0)));
  const share = (v?: number | null) => v == null ? '—' : percent(v, 100);
  return (
    <div className="ca-pulse-plans ca-hovercard-sec">
      <span className="ca-pulse-heading">Plan usage</span>
      <span className="ca-hovercard-meta">Last 5 min</span>
      <span className="ca-hovercard-meta">Last hour</span>
      {plans.map(({ account, bars, hour, asOf }) => {
        const color = seriesColor(account, order);
        const at = new Date(asOf).toLocaleTimeString();
        return (
          <Fragment key={account}>
            <span className="ca-pulse-plan" title={account}><i style={{ backgroundColor: color }} />{account}</span>
            <span className="ca-pulse-history" style={{ color }} aria-hidden="true">
              {bars.map((v, i) => (
                <i key={i} className={cx(v == null && 'is-missing', v === 0 && 'is-zero')}
                  style={{ height: `${100 * (v ?? 0) / scale}%` }}
                  title={`${account} · ${new Date(asOf - (bars.length - i - 1) * 300_000).toLocaleTimeString()} · ${share(v)}`} />
              ))}
            </span>
            <span title={`Five minutes to ${at}`}>{share(bars.at(-1))}</span>
            <span title={`Hour to ${at}`}>{share(hour)}</span>
          </Fragment>
        );
      })}
      <p className="ca-hovercard-meta">Share of the 5-hour allowance used. Each bar spans 5 min.{plans.some((p) => p.hour == null || p.bars.at(-1) == null) && ' A dash means there aren’t enough readings.'}</p>
    </div>
  );
}

interface CardProps extends MachineProps {
  order: string[];
  card: HoverCardState;
  now: PulseNow;
  error: string | null;
}

/** The card over the heartbeat, reading the last hour and day while it's up. */
function PulseCardView({ order, card, now: p, error, load, machines }: CardProps) {
  const { value: c, error: cardError } = useAsked(pulseCard, CARD_MS, true);
  const at = Date.now();
  const flat = p.perMinute === 0;
  const busiest = c?.busiest;
  const people = typists(p.perSecond);
  const novel = novelEvery(p.perSecond);
  const tolstoy = c ? warAndPeace(c.day.output) : null;
  return (
    <HoverCard card={card} label={load ? 'Heartbeat and machine load' : 'Heartbeat'} className="ca-pulsecard">
      {load && <PulseLoad load={load} />}
      <div className={cx('ca-pulse-model', load && 'ca-hovercard-sec')}>
        <div className="ca-pulse-heading">
          <Icon name="activity-heartbeat" size={16} />Model usage
          <span className="ca-hovercard-meta">Last minute</span>
        </div>
        <div className="ca-pulse-rates">
          <span><strong>{p.perMinute.toLocaleString('en-US')}</strong> calls/min</span>
          <span><strong>{rate(p.perSecond)}</strong> tokens/s</span>
        </div>
        {flat && <p className="ca-hovercard-meta">Flatline · {p.lastAt ? `No model calls in the last minute. The last was ${agoPhrase(p.lastAt, at)}.` : 'No model calls yet.'}</p>}
        {(error || cardError) && <p className="ca-hovercard-error">Couldn’t read the heartbeat. {error ?? cardError}</p>}
        {c ? (
          <div className="ca-pulse-hour">
            <span className="ca-hovercard-meta">Last hour</span>
            <span>{count(c.hour.calls, 'call')} · {count(c.hour.sessions, 'session')} · {tokenCount(c.hour.output)} tokens written</span>
          </div>
        ) : !cardError && <p className="ca-hovercard-meta">Reading…</p>}
      </div>
      {!!c?.plans?.length && <RecentPlans plans={c.plans} order={order} />}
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
            {c.models.length > 0 && (
              <>
                <dt>Models</dt>
                <dd className="ca-pulsecard-models">
                  {c.models.map((m) => (
                    <span key={m.key}>
                      <code>{m.key}</code> {percent(m.output, c.hour.output)}
                    </span>
                  ))}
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
