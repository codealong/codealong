// The call window's page (call.rs has its window; src/call.ts the microphone and the voice): a card
// with who you're on with, where they are with it, what's said as captions, Mute and End; with your
// queue, the one it's on and what it's about to do (CallActs.tsx). People read “Talk” for a call
// everywhere. The first time, it says where what you say goes before anything is heard, and waits for
// your OK; a call is made only from here. It closes by itself a moment after the call ends, unless
// there's a reason to read.

import { useCallback, useEffect, useRef, useState } from 'react';
import { callAsked, callPlan, closeCall, onCall, onCallOpen } from '../api';
import { callSays, endedSays, placeCall, type OnCall } from '../call';
import { clock } from '../listening';
import { isQueueTalk } from '../queueTalk';
import { errorText } from '../report';
import { flag, readStored, writeStored } from '../stored';
import type { CallNow, CallPlan, CallQueue } from '../types';
import { CallActs } from './CallActs';
import { Button, cx, Icon, SessionEmblem } from './primitives';
import { useNow } from './useNow';

/** You've been told what of a call goes where, and went on. By where it goes, so another provider's
 *  is told too; and by itself for a talk with your queue, which more goes of. Up to 0.63.0 it was
 *  `callTold`, said before what was said earlier went as well. */
const toldKey = (plan: CallPlan) => `codealong.${isQueueTalk(plan) ? 'callToldQueue' : 'callToldAll'}.${plan.audioGoesTo}`;

/** How long a call that you ended stays up. */
const CLOSES_MS = 900;

/** How long the engine has to say how one ended. */
const SAYS_MS = 4000;

type Shows =
  | { is: 'nothing' }
  | { is: 'looking' }
  /** It can't be made, or it ended for a reason that isn't yours. */
  | { is: 'over'; plan: CallPlan | null; why: string }
  | { is: 'asks'; plan: CallPlan }
  | { is: 'dialing'; plan: CallPlan }
  | { is: 'on'; call: CallNow };

function Face({ plan }: { plan: CallPlan | null }) {
  const drawn = !!(plan?.face?.picture || plan?.face?.emoji);
  return (
    <span className={cx('ca-live-face', !drawn && 'is-plain')} aria-hidden="true">
      {plan && drawn ? <SessionEmblem emblem={plan.face ?? undefined} of={plan.with} size={26} /> : <Icon name={plan?.bot ? 'robot' : plan && isQueueTalk(plan) ? 'inbox' : 'waveform'} size={18} />}
    </span>
  );
}

/** Which of what waits the talk is on, and how much is left of it. */
function On({ queue }: { queue: CallQueue }) {
  const left = queue.left === 0 ? 'Nothing left' : `${queue.left} left`;
  return (
    <div className="ca-call-on">
      <span className="ca-call-at" title={queue.title || undefined}>
        {queue.title || 'Your queue'}
      </span>
      <span className="ca-call-left">{left}</span>
    </div>
  );
}

function Clock({ since }: { since: number }) {
  const now = useNow(1000);
  return <span className="ca-live-clock">{clock(now - since)}</span>;
}

/** The call this window is on, or making: one at a time. Another asked for while one is on leaves
 *  it as it is. */
function useCall() {
  const [shows, setShows] = useState<Shows>({ is: 'nothing' });
  const [muted, setMuted] = useState(false);
  const line = useRef<OnCall | null>(null);
  const quiet = useRef(false);
  // Which asking this is: one given up on, or taken over by the next, changes nothing any more.
  const asking = useRef(0);

  const close = useCallback(() => {
    asking.current++;
    line.current?.hangUp();
    line.current = null;
    setShows({ is: 'nothing' });
    void closeCall();
  }, []);

  const over = useCallback((plan: CallPlan | null, why: string) => {
    line.current = null;
    setShows({ is: 'over', plan, why });
  }, []);

  const dial = useCallback(
    (plan: CallPlan) => {
      const mine = ++asking.current;
      const stale = () => asking.current !== mine;
      quiet.current = false;
      setMuted(false);
      setShows({ is: 'dialing', plan });
      placeCall(plan.with, (why) => !stale() && over(plan, endedSays(why)), stale).then(
        ({ on, call }) => {
          // Hung up while its voice was answering: there was no line yet to end.
          if (stale()) {
            on.hangUp();
            return;
          }
          line.current = on;
          // The engine can say it's on, and Mute be pressed, before its line is here.
          on.mute(quiet.current);
          setShows((was) => (was.is === 'on' && was.call.id === call.id ? was : { is: 'on', call }));
        },
        (e: unknown) => !stale() && over(plan, errorText(e)),
      );
    },
    [over],
  );

  const open = useCallback(
    (who: string) => {
      if (line.current) return;
      const mine = ++asking.current;
      const stale = () => asking.current !== mine;
      setShows({ is: 'looking' });
      callPlan(who).then(
        (plan) => {
          if (stale()) return;
          if (readStored(toldKey(plan), flag, false)) dial(plan);
          else setShows({ is: 'asks', plan });
        },
        (e: unknown) => !stale() && over(null, errorText(e)),
      );
    },
    [dial, over],
  );

  useEffect(() => {
    // Taken as it's told, so a page that reloads later doesn't call them again.
    const offOpen = onCallOpen((who) => {
      void callAsked();
      open(who);
    });
    // A page that has just come up missed the event it was made for.
    void callAsked().then((who) => who && open(who));
    return offOpen;
  }, [open]);

  useEffect(
    () =>
      onCall((call) => {
        if (line.current && line.current.id !== call.id) return;
        if (!call.ended) {
          setShows((was) => (was.is === 'dialing' || was.is === 'on' ? { is: 'on', call } : was));
          return;
        }
        // One that didn't get as far as a line says why as its start is refused.
        if (!line.current) return;
        line.current.hangUp();
        over(call, endedSays(call.whyEnded));
      }),
    [over],
  );

  // One you ended goes by itself; one that ended for a reason stays to be read.
  const yours = shows.is === 'over' && shows.why === endedSays(null);
  useEffect(() => {
    if (!yours) return;
    const t = window.setTimeout(close, CLOSES_MS);
    return () => window.clearTimeout(t);
  }, [yours, close]);

  /** End, pressed. With something still on its way, or being done, it stays up for the engine to say as it
   *  ends what came of that, which it alone knows. */
  const end = () => {
    const on = line.current;
    if (!on || shows.is !== 'on' || !shows.call.queue || (!shows.call.queue.acts.length && shows.call.phase !== 'working')) return close();
    const { call } = shows;
    on.hangUp();
    window.setTimeout(() => line.current === on && over(call, endedSays('Codealong didn’t say what came of what was on its way')), SAYS_MS);
  };

  const mute = () => {
    quiet.current = !quiet.current;
    line.current?.mute(quiet.current);
    setMuted(quiet.current);
  };
  return { shows, muted, mute, dial, close, end };
}

export function Call() {
  const { shows, muted, mute, dial, close, end } = useCall();
  if (shows.is === 'nothing') return null;
  const plan = shows.is === 'on' ? shows.call : shows.is === 'looking' ? null : shows.plan;
  return (
    <section className={cx('ca-call', `is-${shows.is}`, shows.is === 'on' && `is-${shows.call.phase}`)} aria-label="Talk" data-tauri-drag-region="deep">
      <header className="ca-live-head">
        <Face plan={plan} />
        <div className="ca-live-who">
          <span className="ca-live-name">{plan?.name ?? 'Talk'}</span>
          <span className="ca-live-state">
            {shows.is === 'on' && <span className="ca-live-on" aria-hidden="true" />}
            <span className="ca-call-says" title={shows.is === 'on' ? callSays(shows.call, muted) : undefined}>
              {shows.is === 'on' ? callSays(shows.call, muted) : shows.is === 'dialing' ? 'Connecting…' : shows.is === 'asks' ? `Speaks on ${plan?.account}` : shows.is === 'looking' ? 'One moment…' : 'Not talking'}
            </span>
          </span>
        </div>
        {shows.is === 'on' && <Clock since={shows.call.startedAt} />}
      </header>
      {shows.is === 'on' && shows.call.queue && <On queue={shows.call.queue} />}
      {shows.is === 'asks' ? (
        <p className="ca-call-words">
          What you say goes to {shows.plan.audioGoesTo}’s voice, {isQueueTalk(shows.plan) ? 'as does what waits on you as you go through it: names, prompts, todos, what your agents said, and what they ask or wait to run. Your words, the names and what the one you’re on asks go to your decision model too' : 'as do recent messages here and the replies it reads out'}. It uses {shows.plan.account}’s plan while you’re connected, quiet or not. Codealong keeps no audio.
        </p>
      ) : shows.is === 'over' ? (
        <p className="ca-call-words" role="status">
          {shows.why}
        </p>
      ) : (
        <div className="ca-live-window">
          <ol className="ca-live-lines" aria-live="off">
            {shows.is === 'on' && shows.call.lines.length === 0 && <li className="ca-live-line is-aside">{shows.call.queue ? 'Say next, or what to do with the one it’s on.' : 'Say what you want done, or ask how it’s going.'}</li>}
            {shows.is === 'on' && shows.call.lines.map((l, i) => (
              <li key={i} className={cx('ca-live-line', l.mine && 'is-you', l.saying && 'is-live')}>
                {l.text}
              </li>
            ))}
          </ol>
        </div>
      )}
      {shows.is === 'on' && <CallActs call={shows.call} />}
      <div className="ca-call-controls">
        {shows.is === 'asks' ? (
          <>
            <Button variant="ghost" onClick={close}>
              Not now
            </Button>
            <Button
              variant="primary"
              icon="waveform"
              onClick={() => {
                writeStored(toldKey(shows.plan), flag, true);
                dial(shows.plan);
              }}
            >
              Talk
            </Button>
          </>
        ) : shows.is === 'over' ? (
          <Button variant="ghost" onClick={close}>
            Close
          </Button>
        ) : (
          <>
            {shows.is === 'on' && (
              <button type="button" className="ca-live-btn" aria-label={muted ? 'Unmute' : 'Mute'} title={muted ? 'Unmute' : 'Mute: it hears nothing until you unmute'} aria-pressed={muted} onClick={mute}>
                <Icon name={muted ? 'microphone-off' : 'microphone'} size={16} />
              </button>
            )}
            <button type="button" className="ca-live-btn is-stop" aria-label="End" title="End" onClick={end}>
              <Icon name="x" size={16} />
            </button>
          </>
        )}
      </div>
    </section>
  );
}
