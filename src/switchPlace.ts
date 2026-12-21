// Moving a running (or Codealong-hosted) session to another place on the same account and
// session ID: out of Codealong into a terminal, background job or app, or from a terminal or
// background job into Codealong (or another place). Pure rules shared by the composer's place
// dropdown (SessionReply.tsx / SessionAgent.tsx `BoxPlace`) and the session's menu (menus.ts).

import { shortOf } from './devices';
import { closable, stuckMidTurn, waitsInBackground, waitsOnYou } from './lanes';
import { resumeAccount } from './start';
import type { Session, StartAccount, StartPlace, Way } from './types';

/** Where a running or Codealong-hosted session currently runs, as a `StartPlace`; null when it
 *  isn't running or lives in its harness's desktop app (which Codealong can't close to move). */
export function currentPlace(s: Pick<Session, 'hosted' | 'hostApp' | 'live' | 'surface' | 'attachCommand'>, way?: Way | null): StartPlace | null {
  if (s.hostApp) return null;
  if (s.hosted) return 'codealong';
  if (!s.live) return null;
  if (s.attachCommand || way?.kind === 'background') return 'background';
  return s.surface === 'cli' ? 'terminal' : null;
}

/** Whether a running or Codealong-hosted session can move where it runs from this Mac: hosted in
 *  Codealong, or running in a local terminal / background job that Codealong can close. */
export function canSwitchPlace(s: Session, way?: Way | null): boolean {
  if (shortOf(s.key) || s.visitor || s.movedTo || s.hostApp) return false;
  if (s.hosted) return true;
  if (!closable(s)) return false;
  return currentPlace(s, way) !== null;
}

export interface PlaceSwitch {
  /** Where it runs right now. */
  current: StartPlace;
  /** Every place its account can resume a session in, including `current`. */
  places: StartAccount['places'];
  /** What a move waits for right now, as a sentence ends (`once its turn ends`), or null when it
   *  can move immediately. A place picked meanwhile is where it moves then (`moving`). */
  busy: string | null;
  /** Where it moves once it's free, picked while it was busy (`Session.movingTo`, placemove.rs). */
  moving: StartPlace | null;
  /** Move now can move it there at once: it stops the turn, or withdraws what a session Codealong
   *  runs waits on you for, which a terminal's prompt can't be (start.rs `switch_place`). */
  movesNow: boolean;
}

/** Places a running or hosted session can move between, or null when it can't switch from here or
 *  has no other place to move to. */
export function switchPlacesFor(s: Session, account: StartAccount | undefined, way?: Way | null): PlaceSwitch | null {
  if (!account || !canSwitchPlace(s, way)) return null;
  const current = currentPlace(s, way);
  if (!current) return null;
  const places = resumeAccount(account).places;
  if (!places.some((p) => p.place !== current)) return null;
  // Matches `harness::turn_running`: not busy when the turn already ended with only background
  // work left running (including a background command that stalled with `status: 'needs'`).
  const leftRunning = s.background != null || (s.agents?.length ?? 0) > 0 || s.running?.yours === true;
  const turnRunning = s.live && ((s.status === 'working' && !waitsInBackground(s)) || (!leftRunning && stuckMidTurn(s)));
  const busy = turnRunning ? 'once its turn ends' : waitsOnYou(s) ? 'once you’ve answered it' : null;
  const moving = s.movingTo && s.movingTo !== current ? s.movingTo : null;
  const movesNow = !!moving && (!!s.hosted || busy === 'once its turn ends');
  return { current, places, busy, moving, movesNow };
}

/** What a place option says under its name in the place switcher dropdown: picked while the
 *  session is `busy`, a place is where it moves once it's free, and `moving` is the one picked. */
export function switchPlaceNote(place: StartPlace, behind: boolean, isCurrent: boolean, busy: string | null, moving: StartPlace | null = null): string {
  if (isCurrent) return moving ? 'Running here now: pick it to stay' : 'Running here now';
  if (place === moving) return `Moves here ${busy ?? 'once it’s free'}`;
  if (busy) return `Moves it here ${busy}`;
  switch (place) {
    case 'codealong':
      return 'Closes it there and runs it in Codealong';
    case 'terminal':
      return 'Moves it to a new terminal tab';
    case 'background':
      return behind ? 'Moves it to a tab behind your windows' : 'Moves it to the background; attach any time';
    case 'claude-app':
      return 'Moves it to the Claude app';
    case 'codex-app':
      return 'Moves it to the Codex app';
  }
}

/** What Move now says it does to a busy session first: stops its turn, or withdraws what it waits
 *  on you for (start.rs `switch_place`'s `stopped`, handoff.rs `stop_to_move`). */
export function moveNowNote(busy: string | null): string {
  return busy === 'once its turn ends' ? 'Stops its turn, then moves it' : 'Withdraws what it asks you, then moves it';
}
