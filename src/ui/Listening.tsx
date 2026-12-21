// A session that listens (src-tauri/crates/engine/src/listen.rs), wherever it shows:
//
// - `Told`: what Codealong told it, in its conversation. What was heard is drawn as the meeting
//   (the time, who, the words), so the conversation reads as what was said and what its agent made
//   of it, in turn; that its listening began and ended are a line each.
// - `LiveStrip`: over its box while it hears, drawn as a call is: who listens (its face, a bot's
//   among them, and its name), that it's listening and to what, for how long; what's heard as
//   captions (the latest lines and the words being said right now, without who said them) over a
//   dotted wave of how loud what's being said is; its notes, and Stop.
// - `ListeningChip`: on its row.
// - `ListenHost`: the dialog a session's Listen… opens, which the board's windows show; any other
//   window hands the asking to the main window, which has the room for it.
// - `ListenChoices`: what a listening does and hears, to pick, in that dialog and in the quick
//   panel set to listen (Quick.tsx).

import { useEffect, useRef, useState, type ReactNode } from 'react';
import { askMainToListen, hearingStatus, listeningOf, onHearing, onHearingLevel, onListenAsk, onListeningNotes, startListening, stopListening } from '../api';
import { ASK, askProblem, captionsHearing, clock, dotLit, heardLine, hears, macSays, NO_CAPTIONS, onAskedToListen, ROLES, settledGone, SETTLING_MS, WAVE_KEPT, WAVE_TICK_MS, waveAcross, waveColumn, waveEased, waveWith, withLines, withRole, type Captions, type HeardLine, type ListenAsked, type Told as ToldWhat, type WaveColumn } from '../listening';
import { errorText } from '../report';
import { below, showContextMenu } from '../contextMenu';
import { hearingNamed, hearingSays } from '../said';
import type { BarListening, HearingStatus, ListenAsk, ListeningGlance, Session } from '../types';
import { Markdown } from './Markdown';
import { Button, CheckBox, Chip, cx, Dialog, Icon, Seg, SessionEmblem } from './primitives';
import { useNow } from './useNow';

/** One line of a meeting: when, who, the words. One with nobody's name is Codealong's own, about
 *  the transcript (its hearing stopped and started again). */
function Line({ line }: { line: HeardLine }) {
  if (line.who === null) return <li className="ca-heard-aside">{line.text}</li>;
  return (
    <li className={cx('ca-heard-line', line.who === 'You' && 'is-you')}>
      <span className="ca-heard-at">{line.at.slice(0, 5)}</span>
      <span className="ca-heard-who">{line.who}</span>
      <span className="ca-heard-text">{line.text}</span>
    </li>
  );
}

/** A meeting's lines, as its conversation and its transcript both draw them. */
export function HeardLines({ lines }: { lines: HeardLine[] }) {
  return (
    <ol className="ca-heard-lines">
      {lines.map((l, i) => (
        <Line key={i} line={l} />
      ))}
    </ol>
  );
}

/** What Codealong told a listening session, in its conversation. */
export function Told({ told }: { told: ToldWhat }) {
  const [open, setOpen] = useState(false);
  if (told.kind === 'ended') return <div className="ca-thread-note">Listening ended. {told.why}</div>;
  if (told.kind === 'began') {
    return (
      <div className="ca-heard-began">
        <button type="button" className="ca-thread-note ca-heard-toggle" aria-expanded={open} onClick={() => setOpen(!open)}>
          <Icon name="microphone" size={11} stroke={2} />
          Listening began
          <Icon name={open ? 'chevron-down' : 'chevron-right'} size={11} />
        </button>
        {open && <p className="ca-heard-brief">{told.words}</p>}
      </div>
    );
  }
  return (
    <div className="ca-heard" data-heard={`${told.from}-${told.to}`}>
      {told.lines ? (
        <ol className="ca-heard-lines">
          {told.lines.map((l, i) => (
            <Line key={told.from + i} line={l} />
          ))}
        </ol>
      ) : (
        <p className="ca-heard-many">
          Transcript lines {told.from}–{told.to} (too long to show)
        </p>
      )}
      {told.ended && <div className="ca-thread-note">Listening ended. {told.ended}</div>}
    </div>
  );
}

/** The lines each listening's strip showed last in this window, by the listening's id: one shown
 *  again (its session picked again) starts from them, where the engine gives only what its session
 *  hasn't been told yet (listen.rs `tail`). A few lines a listening, for as long as the window is
 *  open. */
const shownBefore = new Map<string, Captions['lines']>();
const resumed = (id: string): Captions => ({ lines: shownBefore.get(id) ?? [], saying: NO_CAPTIONS.saying });

/** What a hearing listening has heard, as captions (listening.ts `Captions`), kept up as it's
 *  heard, and its notes: read once as the strip shows, then from what the server sends. A strip
 *  is drawn afresh for each session and listening (`LiveStrip`), so it starts from what it showed
 *  before and keeps what it shows as it goes. */
function useHeard(key: string, id: string) {
  const [captions, setCaptions] = useState(() => resumed(id));
  const [notes, setNotes] = useState<string | null>(null);
  useEffect(() => void shownBefore.set(id, captions.lines), [id, captions.lines]);
  useEffect(() => {
    let over = false;
    const read = (all: boolean) =>
      void listeningOf(key).then(
        (tail) => {
          if (over || !tail || tail.listening.id !== id) return;
          setNotes(tail.notes ?? null);
          if (all) setCaptions((c) => withLines(c, tail.untold.map((said, i) => ({ n: tail.first + i, said })), tail.first));
        },
        // The strip shows what comes from here on; the conversation has the rest.
        () => {},
      );
    read(true);
    const offHearing = onHearing((h) => {
      if (h.session !== key) return;
      const at = Date.now();
      setCaptions((c) => captionsHearing(c, h, at));
      // Words that settled wait for their line, but not for ever.
      const who = h.who;
      if (who !== undefined && !h.text) window.setTimeout(() => !over && setCaptions((c) => settledGone(c, who, at)), SETTLING_MS);
    });
    const offNotes = onListeningNotes((session) => {
      if (session === key) read(false);
    });
    return () => {
      over = true;
      offHearing();
      offNotes();
    };
  }, [key, id]);
  return { captions, notes };
}

/** Over a listening session's box while it hears: one of its own for each session and listening,
 *  so nothing of one is shown for another. */
export function LiveStrip({ session, listening }: { session: Session; listening: ListeningGlance }) {
  return <Strip key={`${session.key}\n${listening.id}`} session={session} listening={listening} />;
}

/** One line of the strip's captions: the words alone, whoever said them. */
function Caption({ line, live }: { line: HeardLine; live?: boolean }) {
  return <li className={cx('ca-live-line', line.who === null && 'is-aside', live && 'is-live')}>{line.text}</li>;
}

/** Who listens, as a call shows who's on it: a bot's face, or the session's emblem, or a
 *  microphone where it has neither. */
function LiveFace({ session }: { session: Session }) {
  const drawn = !!(session.emblem?.picture || session.emblem?.emoji);
  return (
    <span className={cx('ca-live-face', !drawn && 'is-plain')} aria-hidden="true">
      {drawn ? <SessionEmblem emblem={session.emblem} of={session.key} size={26} /> : <Icon name={session.bot ? 'robot' : 'microphone'} size={18} />}
    </span>
  );
}

/** The wave under the captions: what's being said now, and the second before. What's heard is a
 *  column of dots standing as tall as the louder of you and everyone else is, in the color the
 *  transcript says each in (blue for you, the green of hearing for them); the latest stands by
 *  the buttons in the middle and moves out both ways, fading, as the next comes (listening.ts
 *  `waveAcross`). A line of dots lies along its middle while nothing is heard (asked 2026-12-21:
 *  not a history that scrolls). Drawn on a canvas outside React: a frame at a time while it
 *  moves, and not at all while the window is hidden or the wave lies flat. */
function Wave({ session }: { session: string }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const el = canvas.current;
    if (!el) return;
    const heard = new Map<string, { level: number; at: number }>();
    let columns: WaveColumn[] = [];
    let tickedAt = 0;
    let frame = 0;
    const off = onHearingLevel((l) => {
      if (l.session === session) heard.set(l.who, { level: l.level, at: Date.now() });
    });
    const flat = () => columns.every((c) => c.height === 0);
    const draw = () => drawWave(el, columns, Math.min(1, (performance.now() - tickedAt) / WAVE_TICK_MS));
    const animate = () => {
      frame = 0;
      draw();
      if (!flat() && !document.hidden) frame = requestAnimationFrame(animate);
    };
    const moving = () => void (!frame && !document.hidden && (frame = requestAnimationFrame(animate)));
    draw();
    const tick = window.setInterval(() => {
      const next = waveColumn(heard, Date.now());
      // Quiet on quiet changes nothing: a strip left listening to silence costs nothing.
      if (next.height === 0 && flat()) return;
      columns = waveWith(columns, waveEased(columns[columns.length - 1], next), WAVE_KEPT + 1);
      tickedAt = performance.now();
      moving();
    }, WAVE_TICK_MS);
    const sized = new ResizeObserver(draw);
    sized.observe(el);
    // Hidden, it keeps count but doesn't draw: shown again, it draws where things stand, which a
    // quiet that began while it was hidden wouldn't make it do.
    const shown = () => {
      if (document.hidden) return;
      draw();
      moving();
    };
    document.addEventListener('visibilitychange', shown);
    return () => {
      off();
      window.clearInterval(tick);
      cancelAnimationFrame(frame);
      sized.disconnect();
      document.removeEventListener('visibilitychange', shown);
    };
  }, [session]);
  return <canvas ref={canvas} className="ca-live-wave" aria-hidden="true" />;
}

/** The wave's dots: their pitch and their radius. */
const DOT_PITCH = 5;
const DOT_R = 1.1;

/** How far the strip's buttons reach out from the middle of the wave, in pixels, and a little
 *  more, so the wave starts out from beside them. */
function buttonsReach(el: HTMLCanvasElement): number {
  const box = el.getBoundingClientRect();
  const mid = box.left + box.width / 2;
  let reach = 0;
  for (const b of el.parentElement?.querySelectorAll('.ca-live-btn') ?? []) {
    const r = b.getBoundingClientRect();
    reach = Math.max(reach, Math.abs(r.left - mid), Math.abs(r.right - mid));
  }
  return reach > 0 ? reach + DOT_PITCH : 0;
}

function drawWave(el: HTMLCanvasElement, columns: readonly WaveColumn[], phase: number) {
  const ctx = el.getContext('2d');
  if (!ctx) return;
  const dpr = window.devicePixelRatio || 1;
  const w = el.clientWidth;
  const h = el.clientHeight;
  if (el.width !== Math.round(w * dpr) || el.height !== Math.round(h * dpr)) {
    el.width = Math.round(w * dpr);
    el.height = Math.round(h * dpr);
  }
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, w, h);
  const style = getComputedStyle(el);
  const field = style.getPropertyValue('--line').trim();
  const theirs = style.getPropertyValue('--hearing-solid').trim();
  const yours = style.getPropertyValue('--unread').trim();
  const mid = Math.round(h / 2);
  const rows = Math.floor((h / 2 - DOT_R - 1) / DOT_PITCH);
  const across = Math.floor(w / DOT_PITCH);
  // The dots centered on the strip, as the buttons are.
  const left = (w - across * DOT_PITCH) / 2 + DOT_PITCH / 2;
  const wave = waveAcross(columns, across, phase, buttonsReach(el) / DOT_PITCH);
  const dot = (x: number, y: number) => {
    ctx.beginPath();
    ctx.arc(x, y, DOT_R, 0, Math.PI * 2);
    ctx.fill();
  };
  for (let i = 0; i < across; i++) {
    const x = left + i * DOT_PITCH;
    const col = wave[i];
    const color = col.mine ? yours : theirs;
    for (let r = -rows; r <= rows; r++) {
      const y = mid + r * DOT_PITCH;
      const a = Math.abs(r);
      // The middle row is the line the wave stands on, faint until something's heard; the lit
      // dots thin out towards its tips, the one at its tip lit only as far as the column reaches.
      const lit = a === 0 ? 1 : dotLit(col.height, rows, a);
      if (lit < 1) {
        ctx.fillStyle = field;
        ctx.globalAlpha = 1;
        dot(x, y);
      }
      if (lit > 0) {
        ctx.fillStyle = color;
        ctx.globalAlpha = lit * (a === 0 ? 0.45 + 0.55 * dotLit(col.height, rows, 1) : 1 - (0.55 * a) / (rows + 1));
        dot(x, y);
      }
    }
  }
  ctx.globalAlpha = 1;
}

function Strip({ session, listening }: { session: Session; listening: ListeningGlance }) {
  const sessionKey = session.key;
  // How long it's been listening goes on by the second, as a recording's clock does: on a clock
  // of the strip's own, since the panel's is for words like "5 minutes ago" and ticks far slower.
  const now = useNow(1000);
  const { captions, notes } = useHeard(sessionKey, listening.id);
  const [showNotes, setShowNotes] = useState(false);
  const [stopping, setStopping] = useState(false);
  // Why it didn't stop, said here, where Stop was pressed.
  const [error, setError] = useState<string | null>(null);
  const stop = () => {
    setStopping(true);
    setError(null);
    stopListening(sessionKey).catch((e: unknown) => {
      setStopping(false);
      setError(errorText(e));
    });
  };
  const quiet = captions.lines.length === 0 && captions.saying.size === 0;
  return (
    <section className="ca-live" aria-label="Listening">
      <header className="ca-live-head">
        <LiveFace session={session} />
        <div className="ca-live-who">
          <span className="ca-live-name">{session.bot?.name ?? session.title}</span>
          <span className="ca-live-state">
            <span className="ca-live-on" aria-hidden="true" />
            <span className="ca-live-title">Listening</span>
            <span className="ca-live-hears">{hears(listening)}</span>
          </span>
        </div>
        <span className="ca-live-clock">{clock(now - listening.startedAt)}</span>
      </header>
      {(error ?? listening.problem) && (
        <p className="ca-live-problem" role="status">
          {error ?? listening.problem}
        </p>
      )}
      {listening.waiting && !listening.problem && <p className="ca-live-waiting">{listening.waiting}…</p>}
      {showNotes && notes !== null && (
        <div className="ca-live-notes">
          <Markdown text={notes} />
        </div>
      )}
      {/* A window of its own height whatever comes, so nothing around the strip moves as words
          come in: the latest at the bottom, the older going up out of it. */}
      <div className="ca-live-window">
        <ol className="ca-live-lines" aria-live="off">
          {quiet && <li className="ca-live-line is-aside">What’s said shows here as it’s heard.</li>}
          {captions.lines.map((l) => (
            <Caption key={l.n} line={heardLine(l.said)} />
          ))}
          {[...captions.saying].map(([who, words]) => (
            <Caption key={`saying:${who}`} line={{ at: '', who, text: words.text }} live />
          ))}
        </ol>
      </div>
      <div className="ca-live-stage">
        <Wave session={sessionKey} />
        <div className="ca-live-controls">
          {notes !== null && (
            <button type="button" className="ca-live-btn" aria-label="Notes" title={showNotes ? 'Hide its notes' : 'Show the notes it keeps'} aria-pressed={showNotes} onClick={() => setShowNotes(!showNotes)}>
              <Icon name="notes" size={16} />
            </button>
          )}
          <button type="button" className="ca-live-btn is-stop" aria-label="Stop" title="Stop listening" disabled={stopping} onClick={stop}>
            <Icon name="player-stop" size={16} />
          </button>
        </div>
      </div>
    </section>
  );
}

/** A listening session's chip, on its row. */
export function ListeningChip({ listening }: { listening: ListeningGlance | undefined }) {
  if (!listening) return null;
  return (
    <Chip className={cx('ca-listeningchip', listening.problem && 'is-troubled')} title={listening.problem ?? `Listening: ${hears(listening)}. Its turns don’t wait on you while it does`}>
      <Icon name="microphone" size={12} />
      Listening
    </Chip>
  );
}

/** The sessions hearing now, in the main window's bar whatever it shows: a recording light with
 *  the session's name and how long it has listened, and a click shows the session. While none
 *  hears, the button that starts one is in its place (`onListen`: Listen now, while voice is on,
 *  with the `shortcut` that asks for it from any app), so the light shows where it was pressed.
 *  On the bar that floats it's a pill (Bar.tsx `ListeningPill`). */
export function ListeningNow({ listenings, onShow, onListen, shortcut }: { listenings: readonly BarListening[]; onShow: (l: BarListening) => void; onListen?: () => void; shortcut?: string | null }) {
  if (listenings.length) return <HearingNow listenings={listenings} onShow={onShow} />;
  if (!onListen) return null;
  return <Button icon="microphone" aria-label="Listen now" title={`Listen now: Codealong hears a meeting from the moment you say, and a session started for it keeps its notes${shortcut ? ` (${shortcut} from any app)` : ''}`} onClick={onListen} />;
}

/** A part of its own, so a clock runs by the second only while a session hears. The window's bar
 *  has room for one light: several sessions are counted in it, the clock the first's to begin,
 *  and a click drops a menu of them to pick from. One whose session is still being started
 *  (`starting`) has nothing to show yet. */
function HearingNow({ listenings, onShow }: { listenings: readonly BarListening[]; onShow: (l: BarListening) => void }) {
  const now = useNow(1000);
  const [first] = listenings;
  const one = listenings.length === 1;
  const says = hearingSays(listenings) ?? '';
  const does = !one ? 'Pick one to show' : first.key ? 'Show it' : '';
  return (
    <button
      type="button"
      className="ca-hearing-now"
      title={does ? `${says}\n${does}` : says}
      aria-label={`${says.replace(/\n/g, '. ')}${does ? `. ${does}` : ''}`}
      onClick={(e) => (one ? first.key && onShow(first) : void showContextMenu(listenings.map((l) => ({ label: `${l.title} · ${clock(now - l.startedAt)}`, run: () => onShow(l), enabled: !!l.key })), below(e.currentTarget)))}
    >
      <span className="ca-live-dot" aria-hidden="true" />
      <span className="ca-hearing-now-title">{hearingNamed(listenings)}</span>
      <span className="ca-hearing-now-clock">{clock(now - first.startedAt)}</span>
      {listenings.some((l) => l.problem) && <Icon name="alert" size={12} />}
    </button>
  );
}

/** What a listening does with what it hears, and what it hears, to pick: asked the same way by
 *  the dialog a session's Listen… opens and by the quick panel set to listen (Quick.tsx), which
 *  offers only a meeting's `roles`. `playing` are the apps to offer in place of everything the
 *  Mac plays; `children` go between the two, where the dialog asks for anything to add. Picking
 *  what it does picks what it hears to go with it (listening.ts `withRole`). */
export function ListenChoices({ ask, set, playing, roles = ROLES, children }: { ask: Pick<ListenAsk, 'role' | 'start' | 'mic' | 'system' | 'apps'>; set: (next: Partial<ListenAsk>) => void; playing: HearingStatus['apps']; roles?: typeof ROLES; children?: ReactNode }) {
  const role = roles.find((r) => r.id === ask.role) ?? roles[0];
  return (
    <>
      <div className="ca-listendlg-field">
        <span>What it does</span>
        <Seg label="What it does with what it hears" options={roles.map((r) => ({ id: r.id, label: r.label }))} value={ask.role} onPick={(id) => set(withRole(ask, id))} />
        <small>{role.says}</small>
      </div>
      {ask.role === 'requests' && (
        <label className="ca-listendlg-check">
          <CheckBox checked={ask.start} onChange={(on) => set({ start: on })} />
          <span>Start a session on each right away</span>
          <small>Each in a worktree of its own, as this session’s helper. Otherwise the todos wait for you to start the ones you want.</small>
        </label>
      )}
      {children}
      <div className="ca-listendlg-field">
        <span>Hears</span>
        <label className="ca-listendlg-check">
          <CheckBox checked={ask.mic} onChange={(on) => set({ mic: on })} />
          <span>You, through the microphone</span>
        </label>
        <label className="ca-listendlg-check">
          <CheckBox checked={ask.system} onChange={(on) => set({ system: on, apps: on ? ask.apps : [] })} />
          <span>Everyone else, from what this Mac plays</span>
        </label>
        {ask.system && playing.length > 0 && (
          <div className="ca-listendlg-apps">
            <Seg
              label="Which audio"
              options={[{ id: '', label: 'Everything' }, ...playing.map((a) => ({ id: a.bundle, label: `Only ${a.name}` }))]}
              value={ask.apps[0] ?? ''}
              onPick={(bundle) => set({ apps: bundle ? [bundle] : [] })}
            />
          </div>
        )}
        {/* Speakers or headphones isn't asked: the engine hears which (echo.rs) and says so on
            the strip. Nothing is taken out of the microphone's sound (main.swift `Mic` says why);
            what of its words repeats the Mac's is left out of the transcript (echo.rs `Repeats`). */}
        {ask.mic && ask.system && <small>On speakers the microphone hears the others too. Codealong leaves out what of yours repeats them, though a line can slip through; headphones keep the two apart.</small>}
      </div>
    </>
  );
}

/** What the dialog's box suggests writing, for each thing a listening can do. */
const PROMPT_HINT: Record<ListenAsk['role'], string> = {
  talk: 'What you’re working on, if it doesn’t know',
  notes: 'Who’s on the call, what it’s about',
  coach: 'What you want out of this meeting',
  requests: 'Who’s on the call, what it’s about',
  custom: 'Count how often anyone says “synergy”',
};

/** The dialog that sets a session's listening up. */
function ListenDialog({ asked, onClose }: { asked: ListenAsked; onClose: () => void }) {
  const [ask, setAsk] = useState<ListenAsk>(ASK);
  const [hearing, setHearing] = useState<HearingStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let over = false;
    hearingStatus().then(
      (h) => !over && setHearing(h),
      (e: unknown) => !over && setError(errorText(e)),
    );
    return () => {
      over = true;
    };
  }, []);
  const set = (next: Partial<ListenAsk>) => setAsk((a) => ({ ...a, ...next }));
  const cannot = hearing?.status.why ?? null;
  const problem = cannot ?? askProblem(ask);
  const playing = (hearing?.apps ?? []).filter((a) => a.playing || a.recording);
  const start = () => {
    if (problem || busy) return;
    setBusy(true);
    setError(null);
    startListening(asked.key, ask).then(onClose, (e: unknown) => {
      setBusy(false);
      setError(errorText(e));
    });
  };
  return (
    <Dialog
      className="ca-listendlg"
      title="Listen"
      lede={
        ask.role === 'talk' ? (
          <>
            <b>{asked.title}</b> hears you as you talk, turned into text on this Mac, and takes what you say as if you’d typed it. No audio is kept.
          </>
        ) : (
          <>
            <b>{asked.title}</b> hears a meeting as it’s said, turned into text on this Mac. No audio is kept.
          </>
        )
      }
      busy={busy}
      onClose={onClose}
      onSubmit={start}
      aside={<span className="ca-listendlg-aside">{error ?? problem ?? macSays(hearing?.status, ask)}</span>}
      foot={
        <>
          <Button variant="ghost" size="sm" onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button variant="primary" size="sm" type="submit" icon="microphone" disabled={!!problem || busy}>
            {busy ? 'Starting…' : 'Start listening'}
          </Button>
        </>
      }
    >
      <div className="ca-dialog-body">
        <ListenChoices ask={ask} set={set} playing={playing}>
          <label className="ca-listendlg-field">
            <span>{ask.role === 'custom' ? 'What to do with it' : 'Anything to add'}</span>
            <textarea className="ca-listendlg-prompt" rows={ask.role === 'custom' ? 4 : 2} value={ask.prompt} placeholder={PROMPT_HINT[ask.role]} onChange={(e) => set({ prompt: e.target.value })} />
          </label>
        </ListenChoices>
      </div>
    </Dialog>
  );
}

/** Shows the dialog a session's Listen… asks for. Only a board window has the room for it (`here`):
 *  another window hands the asking to the main window and brings that forward on the session. */
export function ListenHost({ here }: { here: boolean }) {
  const [asked, setAsked] = useState<ListenAsked | null>(null);
  useEffect(() => {
    // Not said when it fails: the main window is there for as long as the app is, and one that's
    // going takes this window with it.
    if (!here) return onAskedToListen((a) => void askMainToListen(a).catch(() => {}));
    const offHere = onAskedToListen(setAsked);
    const offElsewhere = onListenAsk(setAsked);
    return () => {
      offHere();
      offElsewhere();
    };
  }, [here]);
  return asked ? <ListenDialog key={asked.key} asked={asked} onClose={() => setAsked(null)} /> : null;
}
