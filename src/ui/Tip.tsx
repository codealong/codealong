// A tip on using Codealong (tips.ts), under what a window says it's reading while it has nothing
// else to show: the board before the engine's first scan, the PRs view before GitHub's PRs, a
// conversation, a PR's description; and under the end of what waits on you (QueueEnd.tsx). At
// launch it shows with the line over it; a conversation or a description, which often come at
// once, gets one only once its wait has gone on a moment, so switching between them doesn't flash
// one. While the wait goes on another comes round every so often, and Next tip brings one at once.
// The end of what waits keeps its tip while it shows, since the notch is as tall as what it says,
// and takes another each time it's shown. Which tips have shown is kept for every window together, so the next wait, here or in
// another window, starts on one not seen yet. A window that can't be seen shows none, so none counts as seen.
// The shortcuts that work in every app are asked of the engine as the wait starts, so a tip names
// them only while they're on and work (a clash with another app's leaves them off). A working
// session's conversation shows one now and then too, its own way (Working.tsx).

import { Fragment, useCallback, useEffect, useRef, useState } from 'react';
import { quickShortcut, startServerFresh } from '../api';
import { useLatest } from '../latest';
import { chordKeys } from '../menus';
import { readStored, strings, writeStored } from '../stored';
import { freshAsks, offersFresh, waitWords } from '../serverWait';
import { nextTip, shortcutCaps, shownNow, tipShows, TIPS, type Tip as TipData, type TipPlace, type TipShortcuts } from '../tips';
import type { ServerWait } from '../types';
import { MarkLive } from './MarkLive';
import { cx, Icon, Kbd } from './primitives';
import { useNow } from './useNow';
import { useServerWait } from './useServerWait';

/** The tips that have shown, the latest last (tips.ts `shownNow`). */
const SHOWN_KEY = 'codealong.tips.shown';
/** Where a tip shows while a window reads; a working conversation's comes its own way (Working.tsx). */
type ReadingPlace = Exclude<TipPlace, 'working'>;
/** How long a wait goes on before it gets a tip: none at launch, where it's always seconds. */
const TIP_AFTER_MS: Record<ReadingPlace, number> = { board: 0, waiting: 0, quick: 0, session: 700, pr: 700, end: 0 };
/** How long a tip shows before the next, while the wait goes on: time to read two sentences; or
 *  null where it stays until Next tip, or until the window is shown again. The end of what waits
 *  isn't a wait, and the notch is sized to it, so a tip changing there would change its shape. */
const TIP_FOR_MS: Record<ReadingPlace, number | null> = { board: 12_000, waiting: 12_000, quick: 12_000, session: 12_000, pr: 12_000, end: null };
const NO_SHORTCUTS: TipShortcuts = {};

/** The shortcuts that work in every app, asked of the engine; null until it has said them. A tip
 *  waits for them (a few milliseconds), or it would pass over the tips that name them. */
export function useTipShortcuts(): TipShortcuts | null {
  const [shortcuts, setShortcuts] = useState<TipShortcuts | null>(null);
  useEffect(() => {
    let on = true;
    const ask = (which: keyof TipShortcuts) =>
      quickShortcut(which).then(
        (s) => (s.error ? [] : [[which, s.shortcut] as const]),
        // Unasked, the tips that name it don't show: the rest still do.
        () => [],
      );
    void Promise.all([ask('quick'), ask('chat'), ask('waiting'), ask('improve'), ask('main')]).then((found) => on && setShortcuts(Object.fromEntries(found.flat())));
    return () => {
      on = false;
    };
  }, []);
  return shortcuts;
}

/** The next tip for `place`, counted as shown in every window. */
export function takeTip(place: TipPlace, shortcuts: TipShortcuts): TipData | null {
  const shown = readStored(SHOWN_KEY, strings, []);
  const next = nextTip(place, shown, shortcuts);
  if (next) writeStored(SHOWN_KEY, strings, shownNow(shown, next.id));
  return next;
}

/** A tip's words, its keys as caps. */
export function TipWords({ tip, shortcuts }: { tip: TipData; shortcuts: TipShortcuts }) {
  return tip.says.map((p, i) =>
    typeof p === 'string' ? (
      <Fragment key={i}>{p}</Fragment>
    ) : 'chord' in p ? (
      <Kbd key={i} keys={chordKeys(p.chord)} />
    ) : 'shortcut' in p ? (
      <Kbd key={i} keys={shortcutCaps(shortcuts[p.shortcut])} />
    ) : (
      <code key={i} className="ca-ic">
        {p.code}
      </code>
    ),
  );
}

export function Tip({ place, className }: { place: ReadingPlace; className?: string }) {
  const [tip, setTip] = useState<TipData | null>(null);
  const shortcuts = useTipShortcuts();
  const known = shortcuts ?? NO_SHORTCUTS;
  const cuts = useLatest(known);
  const asked = shortcuts !== null;
  const turn = useRef<number | undefined>(undefined);

  const show = useCallback(() => {
    if (document.hidden) return;
    setTip(takeTip(place, cuts.current));
  }, [place, cuts]);

  // The first once it's due, then one every so often; Next tip starts the count again. A window
  // that was hidden when its first was due (the quick panel's page is made hidden) shows one as
  // it comes up; one whose tip stays shows another each time it comes up (the waiting window is
  // hidden, not closed, so its end of what waits is still there when it's opened again).
  const turnFor = TIP_FOR_MS[place];
  const keepTurning = useCallback(() => {
    window.clearInterval(turn.current);
    if (turnFor !== null) turn.current = window.setInterval(show, turnFor);
  }, [show, turnFor]);
  const due = useRef(false);
  const shownOne = useLatest(tip !== null);
  useEffect(() => {
    if (!asked) return;
    const first = window.setTimeout(() => {
      due.current = true;
      show();
      keepTurning();
    }, TIP_AFTER_MS[place]);
    const onVisible = () => {
      if (due.current && (!shownOne.current || turnFor === null) && !document.hidden) show();
    };
    document.addEventListener('visibilitychange', onVisible);
    return () => {
      window.clearTimeout(first);
      window.clearInterval(turn.current);
      document.removeEventListener('visibilitychange', onVisible);
    };
  }, [asked, place, show, keepTurning, shownOne, turnFor]);

  if (!tip) return null;
  const more = TIPS.filter((t) => t.places.includes(place) && tipShows(t, known)).length > 1;
  return (
    <div className={cx('ca-tip', className)} role="note" aria-label="Tip" data-tip={tip.id}>
      <div className="ca-tip-head">
        <span className="ca-label">Tip</span>
        {more && (
          <button
            type="button"
            className="ca-linkbtn ca-tip-next"
            onClick={() => {
              show();
              keepTurning();
            }}
          >
            Next tip
            <Icon name="chevron-right" size={12} />
          </button>
        )}
      </div>
      <p key={tip.id} className="ca-tip-text">
        <TipWords tip={tip} shortcuts={known} />
      </p>
    </div>
  );
}

/**
 * What a window or a pane shows while everything it would show is still being read: the mark at
 * work and what's being read, with the tip under them, in the middle of the room it has (Tip.css
 * sets the tip larger there, its Next tip under it). The main window's board, which takes the
 * panel's room too while it reads, and its PRs view while GitHub's PRs come (App.tsx), the
 * waiting window before the board comes, and a conversation that takes a moment, which `late`
 * keeps from flashing in for a read that doesn't. A `server` reading, a board before the server's
 * first, says instead what the app's start waits on while it waits on one (serverWait.ts): a
 * server switching to a new build has taken minutes.
 */
export function Reading({ what, place, late = false, className, server = false }: { what: string; place: ReadingPlace; late?: boolean; className?: string; server?: boolean }) {
  const wait = useServerWait(server);
  return (
    <div className={cx('ca-reading', late && 'is-late', className)}>
      <MarkLive size={36} status="working" moment={null} />
      {wait ? (
        // A wait of its own starts with nothing asked, as one Start fresh was sent for has ended.
        <WaitLines key={`${wait.kind}:${wait.since}`} wait={wait} place={place} />
      ) : (
        <>
          <p className="ca-reading-what" role="status">
            {what}
          </p>
          <Tip place={place} />
        </>
      )}
    </div>
  );
}

/** What the app's start waits on, where a `server` reading would say what it reads (serverWait.ts),
 *  said again each second for how long it has gone on; its detail in place of the tip. */
function WaitLines({ wait, place }: { wait: ServerWait; place: ReadingPlace }) {
  const now = useNow(1000);
  const { what, detail } = waitWords(wait, now);
  // Start fresh asks first, since it ends agents; once sent, the wait says what comes of it.
  const [asking, setAsking] = useState(false);
  const [sent, setSent] = useState(false);
  const fresh = () => {
    setSent(true);
    // Only a flag for the wait to take, set in this process: failing, the button comes back.
    startServerFresh().catch(() => setSent(false));
  };
  return (
    <>
      <p className="ca-reading-what" role="status">
        {what}
      </p>
      {detail ? <p className="ca-reading-detail">{detail}</p> : <Tip place={place} />}
      {offersFresh(wait, now) && !sent && (
        <div className="ca-reading-fresh">
          {asking ? (
            <>
              <p className="ca-reading-detail">{freshAsks(wait)}</p>
              <div className="ca-reading-actions">
                <button type="button" className="ca-btn ca-btn--ghost" onClick={() => setAsking(false)}>
                  Keep waiting
                </button>
                <button type="button" className="ca-btn ca-btn--primary" onClick={fresh}>
                  End them and start fresh
                </button>
              </div>
            </>
          ) : (
            <button type="button" className="ca-btn" onClick={() => setAsking(true)}>
              Start fresh…
            </button>
          )}
        </div>
      )}
    </>
  );
}
