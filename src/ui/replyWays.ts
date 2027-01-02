// Routing & delivery metadata for SessionReply: how messages and `!` commands reach a session,
// placeholder/footer copy, and bounded per-session caches for delivery ways and send notes.

import { useEffect, useState } from 'react';
import { sessionShellWay, sessionWay } from '../api';
import { awayHint, type Away } from '../away';
import { HARNESS_WORD, sessionPlace } from '../harness';
import { needOf, onlyScheduleAsks, stuckMidTurn, waitsInBackground, waitsOnYou } from '../lanes';
import { keysIn } from '../platform';
import { resumeWords } from '../start';
import type { Session, StartPlace, Way } from '../types';
import { placeIcon } from './StartControls';
import { asideHint } from './SendButton';
import type { Denies } from './SuggestedReplies';

/** Maximum entries kept in per-session module caches so long-running windows don't grow without bound. */
export const MAX_CACHED_SESSIONS = 256;

/** Inserts `key -> value` into `map`, refreshing recency and evicting the oldest entry past `max`. */
export function boundedSet<K, V>(map: Map<K, V>, key: K, value: V, max = MAX_CACHED_SESSIONS): void {
  if (map.has(key)) map.delete(key);
  map.set(key, value);
  while (map.size > max) {
    const oldest = map.keys().next().value;
    if (oldest === undefined) break;
    map.delete(oldest);
  }
}

export type Note = { text: string; error: boolean };

/** Whether typing reaches the session now: anything but one waiting on you to answer a prompt
 *  (a permission, a question through its harness). One that's stuck takes it as its own
 *  terminal does (asked 2026-10-18). */
export function takesReply(s: Session): boolean {
  return !waitsOnYou(s);
}

/** Whether a send from the box answers what it waits on, denying the call or declining the
 *  questions with what you wrote, rather than going as a message. A session Codealong runs takes a
 *  message after its current turn while it waits on a call; questions hold that turn until they're
 *  answered, so a message would wait behind them. Nor one that waits only for you to allow a
 *  schedule's commands: what you write may have nothing to do with it. */
export function boxAnswers(s: Session): boolean {
  return waitsOnYou(s) && !onlyScheduleAsks(s) && (!s.hosted || needOf(s) === 'question');
}

/** What the box says when Stop was asked and the session still looks working after `STOP_WAIT_MS` (useStopControl.ts).
 *  A session Codealong runs has nowhere else to open it, and its adapter may still be waiting
 *  for its underlying CLI to yield before force-cancelling. */
export function stopTimedOutNote(s: Pick<Session, 'hosted'>): string {
  return s.hosted ? 'Its agent hasn’t stopped yet. Give it a moment, or try Stop again.' : 'It still says it’s working. Open it to stop it there.';
}

/** Whether what goes `way` lands in the session's own box as if typed there, its terminal or a
 *  background job's, so a harness's command (`/model`) goes in as one (send.rs `Route::as_typed`).
 *  A message or an app hands the agent the words instead. */
export function typesCommands(way: Way | null | undefined): boolean {
  return way?.kind === 'typed' || way?.kind === 'background';
}

/** What the box asks for, and how a message gets there (`way`, once the engine has said) where the
 *  place chip under the box doesn't say it (a message from Codealong, OpenCode's app); or,
 *  where it can't reach the session itself, what happens instead. A session that isn't running
 *  goes on where its place chip says (`resuming`), else in a terminal. */
export function replyPlaceholder(s: Session, terminal: string, way?: Way | null, resuming?: { place: StartPlace; behind: boolean } | null): string {
  const to = s.asks ? `Answer ${s.account}` : `Send to ${s.account}`;
  // A turn that ended on a reply asking you something is over: this starts the next one. So does
  // one that left only agents or a command running in the background, which goes on with it at
  // once even where its adapter holds the turn open for them, unless messages already wait (send.rs).
  const after = s.status === 'working' && (!waitsInBackground(s) || (s.queued?.length ?? 0) > 0);
  if (s.hosted) return after || (s.status === 'needs' && needOf(s) !== 'reply' && !boxAnswers(s) && !onlyScheduleAsks(s)) ? `${to}: it takes this after its current turn` : to;
  // One working only on what its turn left in the background sits at its prompt: this starts a turn.
  const working = s.status === 'working' && !waitsInBackground(s) ? ': it takes this in as it works' : stuckMidTurn(s) ? ': it takes this once the step it’s stuck on ends' : '';
  switch (way?.kind) {
    // Where it goes is the place chip's under the box (`boxPlace`): the box says it no more.
    case 'typed':
    case 'background':
    case 'codex-app':
      return `${to}${working}`;
    case 'message':
      return `${to} as a message from Codealong${working}`;
    case 'opencode':
      return `${to} via OpenCode${working}`;
    case 'aside':
      return `${to} via Aside${working}`;
    case 'resume':
      return `${to}: it isn’t running, so ${resumeWords(resuming?.place ?? 'terminal', way.app, resuming?.behind)}`;
    case 'claude-app':
      return `${to}: it isn’t running, so the Claude app opens it with this on the clipboard`;
    case 'cursor':
      return `${to}: Cursor opens with this on the clipboard`;
  }
  if (s.harness === 'antigravity' && s.surface === 'app') return `${to}: Antigravity opens with this on the clipboard`;
  if (s.harness === 'cursor' && s.surface === 'app') return `${to}: Cursor opens with this on the clipboard`;
  if (!s.live && s.harness === 'claude') return s.surface === 'app' ? `${to}: it isn’t running, so the Claude app opens it with this on the clipboard` : `${to}: it isn’t running, so this resumes it in ${terminal}`;
  if (!s.live && (s.harness === 'codex' || s.harness === 'antigravity' || s.harness === 'cursor') && s.surface === 'cli') return `${to}: it isn’t running, so this resumes it in ${terminal}`;
  return `${to}${working}`;
}

/** Where a session runs, or where a send goes on with it when it isn't running (`resuming`, the
 *  place picked in its chip's menu and its name there), for the left of its box's foot: by how a
 *  message gets there (`way`), else by where it is. */
export function boxPlace(s: Session, terminal: string, way?: Way | null, resuming?: { place: StartPlace; label: string } | null): { icon: string; label: string; title: string } {
  const runs = (icon: string, label: string) => ({ icon, label, title: `It runs in ${label === 'Background' ? 'the background' : label}` });
  if (s.hosted) return runs(placeIcon('codealong'), 'Codealong');
  if (resuming) return { icon: placeIcon(resuming.place), label: resuming.label, title: `It isn’t running: a send goes on with it in ${resuming.place === 'background' ? 'the background' : resuming.label}` };
  switch (way?.kind) {
    case 'typed':
      return runs(placeIcon('terminal'), way.app);
    case 'background':
      return runs(placeIcon('background'), 'Background');
    case 'resume':
      return { icon: placeIcon('terminal'), label: way.app, title: `It isn’t running: a send goes on with it in ${way.app}` };
    case 'codex-app':
      return runs(placeIcon('codex-app'), 'Codex app');
    case 'claude-app':
      return runs(placeIcon('claude-app'), 'Claude app');
    case 'aside':
      return runs(placeIcon('claude-app'), 'Aside');
  }
  const where = sessionPlace(s, terminal);
  return runs(s.surface === 'cli' ? placeIcon('terminal') : placeIcon('claude-app'), where);
}


/** How a message to each session would go, as the engine last said, so a box that shows again
 *  says it at once. */
const ways = new Map<string, Way | null>();

/** How what's typed gets to the session, asked again as the session starts or stops running
 *  somewhere, for its box to say. Null until the engine says, and for one Codealong runs. */
export function useWay(s: Pick<Session, 'key' | 'live' | 'hosted' | 'pid' | 'surface' | 'attachCommand'>): Way | null {
  const [way, setWay] = useState<Way | null>(() => ways.get(s.key) ?? null);
  useEffect(() => {
    let live = true;
    sessionWay(s.key).then(
      (w) => {
        boundedSet(ways, s.key, w);
        if (live) setWay(w);
      },
      // Said nothing: the box says it as it would before asking.
      () => {},
    );
    return () => {
      live = false;
    };
  }, [s.key, s.live, s.hosted, s.pid, s.surface, s.attachCommand]);
  return way;
}

/** How a command led by `!` would go to each session to run in its own shell, as the engine last
 *  said, so a box that shows again says it at once. */
const shellWays = new Map<string, Way | null>();

/** How ⌥⏎ hands a command led by `!` to the session's harness to run in its own shell (send.rs
 *  `shell_way_in`), asked once the box holds one (`asked`) and again as the session starts or stops
 *  running somewhere. Null where its harness can't take one from here; undefined until the engine
 *  says, when ⌥⏎ sends it and the engine turns it down if it must. */
export function useShellWay(s: Pick<Session, 'key' | 'live' | 'hosted' | 'pid' | 'surface' | 'attachCommand'>, asked: boolean): Way | null | undefined {
  const [way, setWay] = useState<Way | null | undefined>(() => shellWays.get(s.key));
  useEffect(() => {
    if (!asked) return;
    let live = true;
    sessionShellWay(s.key).then(
      (w) => {
        boundedSet(shellWays, s.key, w);
        if (live) setWay(w);
      },
      // Said nothing: ⌥⏎ is offered as it was before asking.
      () => {},
    );
    return () => {
      live = false;
    };
  }, [asked, s.key, s.live, s.hosted, s.pid, s.surface, s.attachCommand]);
  return way;
}

/** Where ⏎ runs a command led by `!` for the session: on its linked Mac, in a terminal of
 *  Codealong's own under it, or in a new tab of your terminal app (`[apps] run_in`). */
export function runsWhere(terminal: string, runsUnder: boolean, machine?: string): string {
  if (machine) return `on ${machine}`;
  return runsUnder ? 'in a terminal under the session' : `in a new ${terminal} tab`;
}

/** What the box's foot says of a command led by `!`: ⏎ runs it in a terminal of yours, the
 *  session told what it printed once it ends; or, where its harness takes one from here (`shell`,
 *  `useShellWay`), that and that ⌥⏎ hands it to the session's own shell instead, in fewer words so
 *  both fit the foot (the button's title says the rest, `bangTitle`). */
export function bangSays(s: Pick<Session, 'account'>, terminal: string, runsUnder: boolean, shell: Way | null, machine?: string): string {
  const where = runsWhere(terminal, runsUnder, machine);
  return keysIn(shell ? `⏎ runs it ${where} · ⌥⏎ in ${s.account}’s own shell` : `⏎ runs it ${where}, as you; ${s.account} is told what it prints once it ends.`);
}

/** The box's button's title for a command led by `!`: what ⏎ does, and ⌥-click or ⌥⏎ where its
 *  harness takes one in the session's own shell (`bangSays`). */
export function bangTitle(s: Pick<Session, 'account' | 'harness'>, terminal: string, runsUnder: boolean, shell: Way | null, machine?: string): string {
  const yours = `Run it ${runsWhere(terminal, runsUnder, machine)}, as you (⏎): ${s.account} is told what it prints once it ends`;
  return keysIn(shell ? `${yours}. ⌥-click or ⌥⏎ runs it in ${s.account}’s own shell instead, as ${HARNESS_WORD[s.harness]}’s ! does` : yours);
}

/** How a send went, by session, for the box showing on it now or, with none, the next. */
const landed = new Map<string, Note>();
/** The boxes showing, by session, each hearing how its session's sends go. */
const hearing = new Map<string, Set<(note: Note) => void>>();

/** Tells the boxes showing on a session how a send went, or keeps it for the next one. Says
 *  whether a box heard. */
export function land(key: string, note: Note): boolean {
  const boxes = hearing.get(key);
  if (!boxes || boxes.size === 0) {
    boundedSet(landed, key, note);
    return false;
  }
  landed.delete(key);
  for (const hear of boxes) hear(note);
  return true;
}


/** The last undelivered send note kept for `key`, if any. */
export function peekLanded(key: string): Note | null {
  return landed.get(key) ?? null;
}

/** Clears any kept send note for `key` once a box has shown it. */
export function clearLanded(key: string): void {
  landed.delete(key);
}

/** Subscribes a mounted box on `key` to future send notes, returning an unsubscribe callback. */
export function subscribeLanded(key: string, hear: (note: Note) => void): () => void {
  const boxes = hearing.get(key) ?? new Set<(note: Note) => void>();
  boxes.add(hear);
  hearing.set(key, boxes);
  return () => {
    boxes.delete(hear);
    if (boxes.size === 0) hearing.delete(key);
  };
}

/** What the empty box says: where what's written goes (`to`, a session's own `replyPlaceholder`), or
 *  what it does to what the session waits on (`denies`); on the side, that it's asked there; and
 *  while nothing reaches its device, that it's written now and sent later. `stops` where a turn can
 *  be stopped from it and keys show all the time. */
export function boxHint(s: Session, to: string, { away, side, denies, stops }: { away: Away | null; side: { running: boolean; keys: boolean } | null; denies?: Denies; stops: boolean }): string {
  if (away) return awayHint(away, s.status === 'needs' && !side);
  if (side) return asideHint(side.running, side.keys);
  if (denies) return denies === 'question' ? `Or decline it, and write to ${s.account} instead` : `Or deny it, and tell ${s.account} what to do instead`;
  return to + (stops ? keysIn(' · esc twice or ⌘. stops its turn') : '');
}

/** What the box has to say when nothing's happened: only the keys that aren't a chat box's usual
 *  ones. ⏎ sends and ⇧⏎ starts a new line, as everywhere, and the placeholder says Escape twice
 *  and ⌘. stop a turn while it can. */
export function hint(waiting: boolean | undefined, next: boolean, allow: boolean, denies?: Denies, written = false, suggested = false): string {
  const keys = hintKeys(waiting, next, allow, denies, written);
  return suggested ? [keys, '↑ suggested replies'].filter(Boolean).join(' · ') : keys;
}

function hintKeys(waiting: boolean | undefined, next: boolean, allow: boolean, denies: Denies | undefined, written: boolean): string {
  const does = denies === 'question' ? 'declines' : 'denies';
  if (waiting && denies && written) return keysIn(`⏎ ${does} it and sends this instead${next ? ' · ⌘⏎ + next' : ''}`);
  if (waiting && denies) return keysIn(allow ? `⌘⏎ allow${next ? ' + next' : ''} · ⏎ ${does} it and sends what you write instead` : `⏎ ${does} it and sends what you write instead`);
  if (waiting) return allow ? keysIn(`⌘⏎ allow${next ? ' + next' : ''} · send this once it isn’t waiting on you`) : 'Send this once it isn’t waiting on you';
  // ⌃⏎ sending into the turn it's taking is said on Send, not here (SessionReply.tsx `sendTitle`).
  return next ? keysIn('⌘⏎ send + next') : '';
}
