// A new session that waits for its first prompt (start.ts `startsOnFirstSend`): a start from the
// quick panel with nothing typed, in the background or in Codealong, where nothing of its own
// opens to write the prompt in. The panel hands it to the main window, whose Sessions panel shows
// it in place of the selected row's (NewSession.tsx) with its box ready, as the Claude app's
// new-session page and Codex's new-thread page are: nothing starts until you send. The send
// starts it as the quick panel would have, and the panel stays, saying it's starting, until the
// board lists the session, which is then selected with the cursor in its box.
//
// A start on a prompt goes the same way, already sent as the panel opens, when the quick panel's
// switch (`[sessions] show_started`) says to show what it starts (`showsStart`): otherwise the
// session only joins the list, while the panel stays on what you picked, since by the time it
// shows you may be reading another. Picking another row before it shows lets it go there.

import type { Harness, Lane, StartPlace, StartSpec } from './types';

/** A start left for its first prompt: the start as it goes, on no prompt yet, what sending does,
 *  in the start row's words (start.ts `startDoes`), the place as the start row's chip says it
 *  (Background), and the account's harness, which a skill's name is written for as it's sent
 *  (skills.ts `writtenFor`). */
export interface NewSession {
  spec: StartSpec;
  does: string;
  placeLabel: string;
  harness: Harness | null;
  /** The places its box's place chip switches it to before it's sent, this one among them
   *  (start.ts `newSessionPlaces`); none where it can't be switched. */
  places?: NewSessionPlace[];
  /** What it was started on, as written, when the quick panel started it on a prompt
   *  (`showsStart`): it's on its way as it opens, on `spec.prompt`. */
  sent?: string;
  /** User-confirmed boundary override for starting this session under a local bot (`start_from_quick`). */
  allowBoundary?: boolean;
}

/** A place a new session can be switched to in its box, as its account offers it, with the start
 *  it would be there and what sending does then. */
export interface NewSessionPlace {
  place: StartPlace;
  label: string;
  behind?: boolean;
  spec: StartSpec;
  does: string;
}

/** The new session switched to `place`, one of its places; as it was where that isn't one. */
export function withNewPlace(draft: NewSession, place: StartPlace): NewSession {
  const p = draft.places?.find((x) => x.place === place);
  return p ? { ...draft, spec: p.spec, does: p.does, placeLabel: p.label } : draft;
}

/** Whether nothing of a session's own opens where it starts: in the background or in Codealong,
 *  where a terminal or an app would come forward by itself. */
export function opensNothing(place: StartPlace | null): boolean {
  return place === 'background' || place === 'codealong';
}

/** Whether a start from the quick panel shows its session in the main window as it starts: where
 *  nothing of its own opens, with the switch on (`on`), or off with ⌥ held for this start alone
 *  (`flip`). */
export function showsStart(place: StartPlace | null, on: boolean, flip: boolean): boolean {
  return opensNothing(place) && on !== flip;
}

/** A new session as the main window shows it: over the row that was selected as it opened, which
 *  it shows in place of (`newSessionAfter`); what's on its way while the start runs, and why the
 *  last one failed, kept here rather than in the panel, which another view unmounts; and once
 *  started, the session the send started, by key, which it gives way to once the board lists it
 *  (`NEW_SESSION_WAIT_MS`). */
export interface NewSessionShown {
  draft: NewSession;
  over: string | null;
  /** When it opened: each open of it is a new panel, which takes the keyboard, and what a start
   *  answers goes only to the open that sent it (`forOpen`). */
  opened: number;
  /** What was sent, as written, while the start runs. */
  sending: string | null;
  error: string | null;
  started: { key: string; at: number; message: string | null } | null;
}

/** How long a session the send started has to show up on the board before the panel stops
 *  waiting for it and says what the start said instead. A background job is listed within a
 *  second or two; one on another Mac comes with that Mac's next board. */
export const NEW_SESSION_WAIT_MS = 30_000;

/** Where what's written to it is kept (drafts.ts): one per worktree, so starting another there
 *  brings back what you'd written, whichever account it's for. */
export function newSessionDraft(spec: Pick<StartSpec, 'laneId'>): string {
  return `new:${spec.laneId}`;
}

/** The new session once the selection is `selected`: it stays while that's the row it opened
 *  over, and goes once another row is picked. One that opened with nothing selected takes the row
 *  the window selects by itself as its list comes in (App.tsx selects the top one). */
export function newSessionAfter(shown: NewSessionShown | null, selected: string | null): NewSessionShown | null {
  if (!shown || shown.over === selected) return shown;
  return shown.over === null ? { ...shown, over: selected } : null;
}

/** `shown` changed by `change` when it's still the open `opened`: a start answers the panel that
 *  sent it, never one opened after it. */
export function forOpen(shown: NewSessionShown | null, opened: number, change: (n: NewSessionShown) => NewSessionShown | null): NewSessionShown | null {
  return shown && shown.opened === opened ? change(shown) : shown;
}

/** The worktree that lists the session `key`, among `lanes`: where the board shows the session
 *  a send started, once it does. */
export function listedIn(lanes: Lane[], key: string): Lane | null {
  return lanes.find((l) => l.sessions.some((s) => s.key === key)) ?? null;
}
