// New session, in the main window's Sessions panel in place of the selected row's (ui/NewSession.tsx):
// a box to write its first prompt in, set to where it starts and what runs it as the quick panel's
// is, with who else could take the prompt over it. + and ⌘N open it, an account at the window's foot
// (on that account), New session here (in that worktree) and a todo's start, and so does the quick
// panel's Start with nothing typed, where nothing of the session's own opens to write the prompt in.
// Nothing starts until you send.
//
// The send starts it as the quick panel would have, and the panel stays, saying it's starting, until
// the board lists the session, which is then selected with the cursor in its box. A start on a
// prompt goes the same way, already sent as the panel opens, when the quick panel is set to go to
// what it starts (`[sessions] show_started`, `showsStart`): otherwise the session only joins the
// list, while the panel stays on what you picked, since by the time it shows you may be reading
// another. Picking another row before it shows lets it go there.

import type { Lane, StartPlace, StartSpec } from './types';

/** What New session opens on: the project whose repos and bots it lists, where it starts and what
 *  runs it as far as whoever opened it said, the todos it's for, and what's written already. What
 *  isn't said is as the box would have it (useStartBox.ts). */
export interface NewSession {
  project?: string;
  /** A worktree's id, or a repo picked (`REPO` and its key). */
  laneId: string | null;
  /** The machine it starts on, by its short id; null for this one, and the worktree's unsaid. */
  device?: string | null;
  /** An agent menu's line (start.ts `agentId`). */
  agent?: string | null;
  effort?: string | null;
  place?: StartPlace | null;
  newWorktree?: boolean;
  incognito?: boolean;
  todos?: string[];
  /** Its box opens on this rather than what you'd written in New session before. */
  prompt?: string;
}

/** A start on its way as New session opens: what it starts, and the prompt as it was written. */
export interface SentStart {
  spec: StartSpec;
  written: string;
}

/** New session as what a start had: a send that fails leaves its box set so. */
export function askOf(spec: StartSpec, agent: string | null): NewSession {
  return { laneId: spec.laneId, agent, effort: spec.effort, place: spec.place, newWorktree: spec.worktree, incognito: spec.incognito, todos: spec.todos };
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

/** New session as the main window shows it: over the row that was selected as it opened, which it
 *  shows in place of (`newSessionAfter`); what its box is set to, what's on its way while the start
 *  runs, and why the last one failed, kept here rather than in the panel, which another view
 *  unmounts; and once started, the session the send started, by key, which it gives way to once the
 *  board lists it (`NEW_SESSION_WAIT_MS`). */
export interface NewSessionShown {
  ask: NewSession;
  /** Its box's draft (`newSessionDraft`), the same for as long as it's open whatever the box comes to
   *  be for. */
  kept: string;
  over: string | null;
  /** The view it opened from, which closing it goes back to. */
  from?: string;
  /** When it opened: each open of it is a new panel, which takes the keyboard, and what a start
   *  answers goes only to the open that sent it (`forOpen`). */
  opened: number;
  /** What was sent, while the start runs and until the board lists it. */
  sending: { written: string; account: string; at: number } | null;
  error: string | null;
  started: { key: string; at: number; message: string | null } | null;
}

/** How long a session the send started has to show up on the board before the panel stops
 *  waiting for it and says what the start said instead. A background job is listed within a
 *  second or two; one on another Mac comes with that Mac's next board. */
export const NEW_SESSION_WAIT_MS = 30_000;

/** New session's own draft (drafts.ts): what's written in its box, which the next one brings back
 *  wherever that starts. */
export const NEW_DRAFT = 'new';

/** Where what's written in a box opened on `ask` is kept: one opened on a prompt has a draft of its
 *  own, its todos' where it's for some, so that takes nothing you'd written, and holds only what you
 *  changed of the prompt. */
export function newSessionDraft(ask: Pick<NewSession, 'prompt' | 'todos'>): string {
  return ask.prompt === undefined ? NEW_DRAFT : `${NEW_DRAFT}:${ask.todos?.join(',') ?? ''}`;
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
