// The heartbeat at the far end of the main window's status bar (StatusBar.tsx): a trace that beats
// once for every model call on any of your accounts, as tall as what it wrote, in its account's
// color in the Analytics window, and lies flat while nothing asks a model anything (pulse.ts draws
// it; pulse.rs reads it from the token ledger). A click opens the Analytics window. Resting on it,
// or a Tab to it, shows a card: how fast it beats and writes, the last hour and day, the busiest
// session and models (a click on the session shows it), and for fun what that writing comes to in
// typists, novels and War and Peace.
//
// It's an experiment (`[experimental] heartbeat`, Settings › Experimental), off as a new
// config.toml has it: the engine then answers that it's off (pulse.rs `answer`), nothing shows, and
// it's asked again only now and then, to show soon after it's turned on.
//
// It asks for the beats every couple of seconds while the window is shown, which keeps the ledger
// reading calls as they're written (pulse.rs `ask`), and not while it's hidden. It moves only
// while a beat is on it or still to come in, and then by an animation the window system runs, not
// the page (pulse.ts says how): the page draws again only when a reading changes what's on it, so
// a busy main thread doesn't make it stutter, and a flat line isn't drawn again at all. With
// reduced motion asked for, it moves only as each reading comes.

import { memo, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { pulse as readPulse, pulseCard, showMain } from '../api';
import { agoPhrase, count } from '../format';
import { BASELINE, BEHIND_MS, drawn, moving, novelEvery, percent, place, rate, RUN_FRAMES, RUN_MS, STRIP_W, TRACE_H, TRACE_W, typists, warAndPeace, type Placed, type Placing } from '../pulse';
import { money, seriesColor, tokenCount } from '../spend';
import type { Pulse as PulseNow } from '../types';
import { HoverCard, useHoverCard, type HoverCardState } from './HoverCard';
import { cx, Icon } from './primitives';

/** How often it asks for the beats while the window's shown, and for the card's numbers while
 *  the card's up. */
const ASK_MS = 2_000;
const CARD_MS = 5_000;
/** How often it asks while the heartbeat's turned off. */
const OFF_ASK_MS = 15_000;

interface Props {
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
const NONE: Placed[] = [];

export function Pulse({ order, onOpen }: Props) {
  const shown = useShown();
  const [every, setEvery] = useState(ASK_MS);
  const { value: read, error } = useAsked(readPlacing, every, shown);
  const wants = read && !read.on ? OFF_ASK_MS : ASK_MS;
  if (wants !== every) setEvery(wants);
  const card = useHoverCard();
  if (!read?.on) return null;
  const flat = !read || read.perMinute === 0;
  const said = read ? `${count(read.perMinute, 'model call')} a minute, ${rate(read.perSecond)} tokens a second` : 'not read yet';
  return (
    <>
      <button
        type="button"
        ref={(el) => void (card.anchor.current = el)}
        className={cx('ca-pulse', flat && 'is-flat', !!error && 'is-stale')}
        aria-label={`Heartbeat: ${said}. Show Analytics`}
        onClick={() => {
          card.close();
          onOpen();
        }}
        onMouseEnter={card.show}
        onMouseLeave={card.hide}
        onFocus={(e) => e.currentTarget.matches(':focus-visible') && card.show()}
        onBlur={card.hide}
      >
        <Trace beats={read?.placed ?? NONE} order={order} runs={shown} />
      </button>
      {card.open && <PulseCardView card={card} now={read} error={error} />}
    </>
  );
}

interface TraceProps {
  beats: readonly Placed[];
  order: string[];
  /** Off while the window's hidden: it doesn't move then. */
  runs: boolean;
}

/** The line and its beats. The beats are drawn on a strip that an animation slides along behind
 *  the trace, from the time the run starts at its right end (`from`) for `RUN_MS`, when it's laid
 *  out again; the page draws again only with a reading, and the board's own updates leave it be. */
const Trace = memo(function Trace({ beats, order, runs }: TraceProps) {
  const strip = useRef<HTMLSpanElement>(null);
  const [from, setFrom] = useState(() => Date.now() - BEHIND_MS);
  const end = Date.now() - BEHIND_MS;
  const moves = runs && canRun() && !stillAsked() && moving(beats, end);
  useLayoutEffect(() => {
    const el = strip.current;
    if (!moves || !el) return;
    const into = Date.now() - BEHIND_MS - from;
    // A run that would have ended, or one laid out before a clock went back, starts again from now,
    // before the page is painted.
    if (into < 0 || into >= RUN_MS) {
      setFrom(Date.now() - BEHIND_MS);
      return;
    }
    const run = el.animate(RUN_FRAMES, { duration: RUN_MS, easing: 'linear', fill: 'forwards' });
    run.currentTime = into;
    run.onfinish = () => setFrom(Date.now() - BEHIND_MS);
    return () => run.cancel();
  }, [moves, from]);
  // Without a run (nothing on it, reduced motion, the window hidden), the strip stands still with
  // its right end now, and is drawn afresh at each reading.
  const origin = moves ? from : end;
  return (
    <span className="ca-pulse-trace" aria-hidden="true">
      <svg className="ca-pulse-line" width={TRACE_W} height={TRACE_H} viewBox={`0 0 ${TRACE_W} ${TRACE_H}`}>
        <path className="ca-pulse-base" d={BASELINE} />
      </svg>
      <span ref={strip} className="ca-pulse-strip">
        <svg width={STRIP_W} height={TRACE_H} viewBox={`0 0 ${STRIP_W} ${TRACE_H}`}>
          {drawn(beats, origin, STRIP_W).map(({ key, beat, d }) => (
            <path key={key} className="ca-pulse-beat" d={d} style={{ stroke: seriesColor(beat.account, order) }} />
          ))}
        </svg>
      </span>
    </span>
  );
}, (a, b) => a.beats === b.beats && a.runs === b.runs && a.order.join('\n') === b.order.join('\n'));

interface CardProps {
  card: HoverCardState;
  now: PulseNow | null;
  error: string | null;
}

/** The card over the heartbeat, reading the last hour and day while it's up. */
function PulseCardView({ card, now: p, error }: CardProps) {
  const { value: c, error: cardError } = useAsked(pulseCard, CARD_MS, true);
  const at = Date.now();
  const flat = !p || p.perMinute === 0;
  const busiest = c?.busiest;
  const people = p ? typists(p.perSecond) : 0;
  const novel = p ? novelEvery(p.perSecond) : null;
  const tolstoy = c ? warAndPeace(c.day.output) : null;
  return (
    <HoverCard card={card} label="Heartbeat" className="ca-pulsecard">
      <div className="ca-hovercard-head">
        <Icon name="activity-heartbeat" size={14} />
        <span className="ca-pulsecard-rate">{flat ? 'Flatline' : `${count(p.perMinute, 'beat')} a minute`}</span>
      </div>
      <p className="ca-hovercard-meta">
        {flat
          ? p?.lastAt
            ? `No model calls in the last minute: the last was ${agoPhrase(p.lastAt, at)}.`
            : 'No model calls yet.'
          : 'Each beat is a model call on one of your accounts, as tall as what it wrote, in its account’s color.'}
      </p>
      {(error || cardError) && <p className="ca-hovercard-error">Couldn’t read the heartbeat: {error ?? cardError}</p>}
      <dl className="ca-pulsecard-rows">
        <dt>Writing</dt>
        <dd>{p ? `${rate(p.perSecond)} tokens a second` : '…'}</dd>
        {c ? (
          <>
            <dt>Busiest minute</dt>
            <dd>{rate(c.peakPerSecond)} a second, in the last hour</dd>
            <dt>Last hour</dt>
            <dd>
              {count(c.hour.calls, 'call')} by {count(c.hour.sessions, 'session')}, {tokenCount(c.hour.output)} tokens written
            </dd>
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
          </>
        ) : (
          !cardError && (
            <>
              <dt>Last hour</dt>
              <dd>Reading…</dd>
            </>
          )
        )}
      </dl>
      {(people > 0 || tolstoy) && (
        <div className="ca-hovercard-sec">
          <p className="ca-label">For fun</p>
          {people > 0 && <p>As fast as {people === 1 ? 'one person' : `${people.toLocaleString('en-US')} people`} typing flat out</p>}
          {novel && <p>A novel every {novel}</p>}
          {tolstoy && <p>The last day: {tolstoy}</p>}
        </div>
      )}
      <p className="ca-hovercard-meta ca-pulsecard-foot">{p?.asOf ? `Read ${agoPhrase(p.asOf, at)}. ` : ''}Click for Analytics.</p>
    </HoverCard>
  );
}
