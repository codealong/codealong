// The line at the end of a conversation while its agent works (working.ts says when a tip comes):
// a small square tumbling, and how long it has worked on what you last asked, quiet, where its
// words will come. A hosted session's running tool before its record has it sits on the same line
// (`RunningTool`), so its coming and going never moves the conversation above it. Now and then a
// tip, on the line's right, out of the way of the agent's words;
// only in the main window's panel, since a card is read at a glance. A session whose turn is over
// that only waits on a command it left running in the background has another line in its place
// (`Waiting`): its clock and the command.

import { useEffect, useLayoutEffect, useState, useSyncExternalStore } from 'react';
import { duration } from '../format';
import { waitingHelpersWords, waitingOnHelpers, waitsInBackground, workingSince } from '../lanes';
import type { LiveReply } from '../liveReply';
import { readStored, writeStored, type Codec } from '../stored';
import { TIPS, tipShows } from '../tips';
import type { Session } from '../types';
import { claimed, turnOf, workingTip, type TipClaim } from '../working';
import { SessionGlyph } from './primitives';
import { takeTip, TipWords, useTipShortcuts } from './Tip';

/** The tips turns got, the latest last, for every window (working.ts `workingTip`). */
const CLAIMS_KEY = 'codealong.tips.working';
/** As JSON; a claim that doesn't read is left out. */
const CLAIMS: Codec<TipClaim[]> = {
  parse: (raw) => {
    const v: unknown = JSON.parse(raw);
    if (!Array.isArray(v)) return undefined;
    return v.flatMap((c: unknown) => {
      if (!c || typeof c !== 'object') return [];
      const { turn, id, at } = c as Record<string, unknown>;
      return typeof turn === 'string' && typeof id === 'string' && typeof at === 'number' ? [{ turn, id, at }] : [];
    });
  },
  format: (claims) => JSON.stringify(claims),
};
const readClaims = () => readStored<TipClaim[]>(CLAIMS_KEY, CLAIMS, []);
/** How often the line looks at the clock: on the clock's own beat, so windows move on together. */
const TICK_MS = 10_000;

/** The time, again at each multiple of `everyMs` on the clock. */
function useClock(everyMs: number): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    let id = 0;
    const next = () => {
      id = window.setTimeout(
        () => {
          setNow(Date.now());
          next();
        },
        everyMs - (Date.now() % everyMs) + 20,
      );
    };
    next();
    return () => window.clearTimeout(id);
  }, [everyMs]);
  return now;
}

/** The line's head: the square tumbling, `word` where there's news to say, and how long it has gone
 *  on (`took`, none where that isn't known). */
function Head({ word, took }: { word?: string; took: string | null }) {
  return (
    <span className="ca-working-head">
      <span className="ca-working-tumble" role="img" aria-label="Working">
        <i />
      </span>
      <span className="ca-working-line">
        {word && (
          <span key={word} className="ca-working-word">
            {word}
          </span>
        )}
        {took !== null && <span className="ca-working-for">{took}</span>}
      </span>
    </span>
  );
}

/** The call a hosted session is running before its record has it, drawn on the working line's own
 *  row so its coming and going never shifts the conversation above it. */
function RunningTool({ reply, pending }: { reply: LiveReply; pending: boolean }) {
  const tool = useSyncExternalStore(reply.subscribe, () => {
    if (pending) return null;
    const st = reply.get();
    return st && !st.text && st.tool ? st.tool : null;
  });
  if (!tool) return null;
  return (
    <span className="ca-working-tool" title={`Running ${tool}`}>
      Running <span className="ca-working-tool-name">{tool}</span>
    </span>
  );
}

export function Working({ session: s, tips, reply, pending = false, onGrow }: { session: Session; tips: boolean; reply?: LiveReply; pending?: boolean; onGrow: () => void }) {
  const now = useClock(TICK_MS);
  const since = workingSince(s) ?? s.lastPromptAt;
  const took = duration(since, now);
  const turn = turnOf(s.key, s.lastPromptAt);
  // Read again at each beat: another window may have given this turn its tip. A window that can't
  // be seen takes none, so none counts as seen.
  const due = tips ? workingTip(readClaims(), turn, now - since, now) : null;
  // A longer time (9m becoming 10m) can leave the tip no room beside it, and put it under.
  useLayoutEffect(onGrow, [onGrow, took]);
  return (
    <div className="ca-working">
      <Head took={took} />
      {reply && <RunningTool reply={reply} pending={pending} />}
      {due && (due !== 'take' || !document.hidden) && <WorkingTip kept={due === 'take' ? null : due.keep} turn={turn} since={since} onGrow={onGrow} />}
    </div>
  );
}

/** The line under a side conversation's question while its copy answers it (SideStrip.tsx), so
 *  a copy at work for minutes on a command reads as working: `word` while there's one to say, and
 *  how long since it was asked. No tips: the conversation beside it has its own line for those. */
export function WorkingLine({ since, word }: { since: number | null; word?: string }) {
  const now = useClock(TICK_MS);
  return (
    <div className="ca-working" role="status">
      <Head word={word} took={since === null ? null : duration(since, now)} />
    </div>
  );
}

/** In the working line's place, for a session whose turn is over that waits on a command or
 *  agents it left running in the background (lanes.ts `waitsInBackground`), or that waits on a
 *  command in a terminal (`Session.running`): one you allowed, which its agent waits on, or one you
 *  ran for it, whose output goes to it when it ends (`yours`). The clock the list and its header
 *  draw, and what it waits on, in the engine's words for its excerpt; the command on one line, all
 *  of it on hover, and the agents as the excerpt counts them, what each is for on hover. Where a
 *  command of yours goes once it ends follows it, under it when the line has no room. */
export function Waiting({ session: s, onGrow }: { session: Session; onGrow: () => void }) {
  const now = useClock(TICK_MS);
  const helpers = waitingOnHelpers(s) ? s.waitingHelpers : undefined;
  const took = helpers && helpers.since > 0 ? duration(helpers.since, now) : null;
  useLayoutEffect(onGrow, [onGrow, took]);
  const run = s.running;
  // "" when the engine couldn't read the command. Shown on one line; on hover as it was written.
  const command = (run?.command ?? s.background)?.replace(/\s+/g, ' ').trim();
  const agents = s.agents ?? [];
  return (
    <div className="ca-working is-waiting">
      <span className="ca-working-head">
        <SessionGlyph s={s} size={14} />
        <span className="ca-working-line">
          {run ? (
            <>
              <span className="ca-working-word is-lead">{run.yours ? `Your command in ${run.terminal}` : `Running in ${run.terminal}`}</span>
              <code className="ca-ic" title={run.command}>
                {command}
              </code>
            </>
          ) : helpers ? (
            <>
              <span className="ca-working-word">{waitingHelpersWords(helpers)}</span>
              {took !== null && <span className="ca-working-for">{took}</span>}
            </>
          ) : agents.length > 0 ? (
            <span className="ca-working-word" title={agents.filter((a) => a.trim()).join('\n') || undefined}>
              {s.excerpt ?? 'Waiting on its background agents'}
            </span>
          ) : command ? (
            <>
              <span className="ca-working-word is-lead">Waiting on</span>
              <code className="ca-ic" title={s.background ?? undefined}>
                {command}
              </code>
            </>
          ) : (
            <span className="ca-working-word">Waiting on a command in the background</span>
          )}
        </span>
      </span>
      {run?.yours && <span className="ca-working-then">What it prints goes to {s.account} when it ends</span>}
    </div>
  );
}

/** The activity line at the end of a session's thread: its working indicator, what it waits on in
 *  the background or in a terminal, or the reporting helpers it waits on; none when stalled or
 *  quiet. */
export function SessionActivity({ session: s, tips, reply, pending = false, onGrow }: { session: Session; tips: boolean; reply?: LiveReply; pending?: boolean; onGrow: () => void }) {
  if (s.stalledSince) return null;
  if (s.status === 'working') {
    return s.running || waitsInBackground(s) ? <Waiting session={s} onGrow={onGrow} /> : <Working session={s} tips={tips} reply={reply} pending={pending} onGrow={onGrow} />;
  }
  return waitingOnHelpers(s) ? <Waiting session={s} onGrow={onGrow} /> : null;
}

/** The turn's tip: the one it got, or a new one once the shortcuts are known. */
function WorkingTip({ kept, turn, since, onGrow }: { kept: TipClaim | null; turn: string; since: number; onGrow: () => void }) {
  const shortcuts = useTipShortcuts();
  const [taken, setTaken] = useState<TipClaim | null>(null);
  useEffect(() => {
    if (kept || taken || !shortcuts) return;
    // Asked again: another window may have given one, to this turn or another, while this one
    // waited on the shortcuts.
    const claims = readClaims();
    const now = Date.now();
    const due = workingTip(claims, turn, now - since, now);
    if (due === null) return;
    if (due !== 'take') {
      setTaken(due.keep);
      return;
    }
    const tip = takeTip('working', shortcuts);
    if (!tip) return;
    const claim = { turn, id: tip.id, at: now };
    writeStored(CLAIMS_KEY, CLAIMS, claimed(claims, claim));
    setTaken(claim);
  }, [kept, taken, shortcuts, turn, since]);
  // Two windows that took one at once show the one kept, once they read it.
  const id = (kept ?? taken)?.id;
  const tip = id ? TIPS.find((t) => t.id === id) : undefined;
  const shows = !!tip && !!shortcuts && tipShows(tip, shortcuts);
  useLayoutEffect(() => {
    if (shows) onGrow();
  }, [shows, tip, onGrow]);
  if (!shows) return null;
  return (
    <p key={tip.id} className="ca-working-tip" role="note" aria-label="Tip" data-tip={tip.id}>
      <span className="ca-label">Tip</span> <TipWords tip={tip} shortcuts={shortcuts} />
    </p>
  );
}
