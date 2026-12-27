// A session that listens (src-tauri/crates/engine/src/listen.rs), wherever it shows:
//
// - `Told`: what Codealong told it, in its conversation. What was heard is drawn as the meeting
//   (the time, who, the words), so the conversation reads as what was said and what its agent made
//   of it, in turn; that its listening began and ended are a line each.
// - `LiveStrip`: over its box while it hears, drawn as a call is: who listens (its face, a bot's
//   among them, and its name), that it's listening and to what, for how long; what's heard as
//   captions (the latest lines and the words being said right now, without who said them) over a
//   dotted wave of how loud what's being said is (ListeningWave.tsx); its notes, and Stop. One that
//   talks with you says where its session is with that too (listening.ts `talkShows`).
// - `ListeningChip`: on its row.
// - `ListenHost`: the dialog a session's Listen… opens, which the board's windows show; any other
//   window hands the asking to the main window, which has the room for it.
// - `ListenChoices`: what a listening does and hears, to pick, in that dialog and in the quick
//   panel set to listen (Quick.tsx).

import { useEffect, useState, type ReactNode } from 'react';
import { askMainToListen, hearingStatus, listeningOf, onHearing, onListenAsk, onListeningNotes, startListening, stopListening } from '../api';
import { askFor, askProblem, captionsHearing, clock, heardLine, hears, macSays, NO_CAPTIONS, onAskedToListen, MEETING_ROLES, ROLES, settledGone, SETTLING_MS, talkShows, withLines, withRole, type Captions, type HeardLine, type ListenAsked, type Told as ToldWhat } from '../listening';
import { errorText } from '../report';
import { below, showContextMenu } from '../contextMenu';
import { hearingNamed, hearingSays } from '../said';
import type { BarListening, HearingStatus, ListenAsk, ListeningGlance, Session } from '../types';
import { Markdown } from './Markdown';
import { Button, CheckBox, Chip, cx, Dialog, Icon, Seg, SessionEmblem } from './primitives';
import { Wave } from './ListeningWave';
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
  // How many lines its session has been told: any after that wait. Null until it's read.
  const [told, setTold] = useState<number | null>(null);
  useEffect(() => void shownBefore.set(id, captions.lines), [id, captions.lines]);
  useEffect(() => {
    let over = false;
    const read = (all: boolean) =>
      void listeningOf(key).then(
        (tail) => {
          if (over || !tail || tail.listening.id !== id) return;
          setNotes(tail.notes ?? null);
          setTold(tail.listening.told);
          if (all) setCaptions((c) => withLines(c, tail.untold.map((said, i) => ({ n: tail.first + i, said })), tail.first));
        },
        // The strip shows what comes from here on; the conversation has the rest.
        () => {},
      );
    read(true);
    const offHearing = onHearing((h) => {
      if (h.session !== key) return;
      const at = Date.now();
      if (h.told !== undefined) setTold(h.told);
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
  return { captions, notes, told };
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

function Strip({ session, listening }: { session: Session; listening: ListeningGlance }) {
  const sessionKey = session.key;
  // How long it's been listening goes on by the second, as a recording's clock does: on a clock
  // of the strip's own, since the panel's is for words like "5 minutes ago" and ticks far slower.
  const now = useNow(1000);
  const { captions, notes, told } = useHeard(sessionKey, listening.id);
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
  const talk = listening.role === 'talk' ? talkShows(session) : null;
  const held = told !== null && (captions.lines[captions.lines.length - 1]?.n ?? 0) > told;
  const aside = talk?.aside ?? (talk?.is === 'working' && held ? 'Waiting for its turn to end' : null);
  const quiet = !aside && !talk?.question && captions.lines.length === 0 && captions.saying.size === 0;
  return (
    <section className={cx('ca-live', talk && `is-${talk.is}`)} aria-label="Listening">
      <header className="ca-live-head">
        <LiveFace session={session} />
        <div className="ca-live-who">
          <span className="ca-live-name">{session.bot?.name ?? session.title}</span>
          <span className="ca-live-state">
            <span className="ca-live-on" aria-hidden="true" />
            <span className="ca-live-title">{talk?.title ?? 'Listening'}</span>
            <span className="ca-live-hears">{talk?.says ?? hears(listening)}</span>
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
          {talk?.question && <li className="ca-live-line">{talk.question}</li>}
          {[...captions.saying].map(([who, words]) => (
            <Caption key={`saying:${who}`} line={{ at: '', who, text: words.text }} live />
          ))}
          {aside && <li className="ca-live-line is-aside">{aside}</li>}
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
 *  the dialog a session's Listen… opens and by the quick panel set to listen (Quick.tsx), each with
 *  the `roles` it offers. `playing` are the apps to offer in place of everything the
 *  Mac plays; `children` go between the two, where the dialog asks for anything to add. Picking
 *  what it does picks what it hears to go with it (listening.ts `withRole`). */
export function ListenChoices({ ask, set, playing, roles = ROLES, leaveOut = false, children }: { ask: Pick<ListenAsk, 'role' | 'start' | 'mic' | 'system' | 'apps' | 'leaveOut'>; set: (next: Partial<ListenAsk>) => void; playing: HearingStatus['apps']; roles?: typeof ROLES; leaveOut?: boolean; children?: ReactNode }) {
  const role = roles.find((r) => r.id === ask.role) ?? roles[0];
  return (
    <>
      <div className="ca-listendlg-field">
        <span>What it does</span>
        {roles.length > 1 && <Seg label="What it does with what it hears" options={roles.map((r) => ({ id: r.id, label: r.label }))} value={ask.role} onPick={(id) => set(withRole(ask, id))} />}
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
        {ask.role === 'talk' && ask.mic && !ask.system && leaveOut && (
          <label className="ca-listendlg-check">
            <CheckBox checked={!!ask.leaveOut} onChange={(on) => set({ leaveOut: on })} />
            <span>Leave out what this Mac plays</span>
            <small>A podcast or video on speakers would read as you. It’s heard only to tell the two apart, and never sent. While someone in it is speaking, answers take up to three seconds longer.</small>
          </label>
        )}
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

/** The one role of a talk in writing, whose dialog has none to pick. */
const TALK_ROLES = ROLES.filter((r) => r.id === 'talk');

/** The dialog that sets a session's listening up. */
function ListenDialog({ asked, onClose }: { asked: ListenAsked; onClose: () => void }) {
  // One on another Mac hears with this one's ear, which can't leave out what this Mac plays.
  const canLeaveOut = !asked.key.startsWith('@');
  const [ask, setAsk] = useState<ListenAsk>({ ...askFor(asked), leaveOut: canLeaveOut });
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
      title={asked.talk ? 'Talk, written replies' : 'Listen'}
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
            {busy ? 'Starting…' : asked.talk ? 'Start talking' : 'Start listening'}
          </Button>
        </>
      }
    >
      <div className="ca-dialog-body">
        <ListenChoices ask={ask} set={set} playing={playing} roles={asked.talk ? TALK_ROLES : MEETING_ROLES} leaveOut={canLeaveOut}>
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
  return asked ? <ListenDialog key={`${asked.key} ${!!asked.talk}`} asked={asked} onClose={() => setAsked(null)} /> : null;
}
