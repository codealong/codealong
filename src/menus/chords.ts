// Keyboard shortcut tables and chord matching for session, worktree, PR, reply, suggestion and
// project actions (re-exported by menus.ts).

import { inPreview } from '../api';
import type { MenuAction, MenuGroup } from '../contextMenu';
import { held as modsHeld } from '../platform';
import { chordPressed, QUEUE_CHORDS, type Key } from '../queue';
import { AUTO_SNOOZE_CHORD, autoSnoozeIn, SNOOZE_CHORDS, snoozeChordIndex, snoozeChorded as timeChorded, type AutoSnooze } from '../snooze';
import type { SessionActions, SessionsActions } from '../menus';
import type { LaneActions, LanesActions, PrsActions } from './entities';

/** ⌃` opens a new terminal in the folder of what a window shows, as it opens VS Code's terminal:
 *  the same chord in every view, from a text field too. */
export const TERMINAL_CHORD = 'Ctrl+`';
/** The main window's keys for actions, shown beside them in its menus: a letter, or the terminal's
 *  chord, which is the same everywhere. */
export const KEYS: Partial<Record<keyof SessionActions | keyof LaneActions, string>> = { seen: 'E', unread: 'U', pin: 'P', archive: 'A', rename: 'R', terminal: TERMINAL_CHORD, ownTerminal: TERMINAL_CHORD };
/** The same actions' chords, which work in every view and from Sessions' box, where letters alone
 *  do nothing: ⌘E marks seen (and goes on, where a window works through what waits on you: it's
 *  the queue's key, queue.ts), ⇧⌘E marks done, beside it, ⇧⌘M asks to merge the PR and mark it
 *  done (Merge and done…), ⌃⌘0 moves a session to the top, beside ⌃⌘1 to ⌃⌘7's snoozes and ⌃⌘8's
 *  to the time its reply suggests, and ⌃⌘ and the letter runs the rest. Closing a session's terminal,
 *  marking it done, which closes it too, and merging have a chord and no letter of their own:
 *  they're not ones to press by mistake. */
export const CHORDS: typeof KEYS = { seen: QUEUE_CHORDS.seen[0], done: 'Shift+Cmd+E', mergeDone: 'Shift+Cmd+M', snooze: AUTO_SNOOZE_CHORD, unread: 'Ctrl+Cmd+U', pin: 'Ctrl+Cmd+P', raise: 'Ctrl+Cmd+0', archive: 'Ctrl+Cmd+A', rename: 'Ctrl+Cmd+R', close: 'Ctrl+Cmd+W', terminal: TERMINAL_CHORD, ownTerminal: TERMINAL_CHORD };
/** The keys that send the replies suggested for a session (SuggestedReplies.tsx), the first to
 *  the sixth, as the quick panel's ⌘1 to ⌘9 do its rows: from the session's box or the list of
 *  them, and from anywhere in a window whose keyboard works through what waits on you (the notch,
 *  the waiting window). Each reply shows its key while it works, and its menu too. From the main
 *  window's list, ⌘ and a digit still open the selected row's places (mainKeys.ts); a box takes
 *  no ⌘ and a digit of its own. As many as `codealong session suggest` takes (suggestions.rs
 *  `MOST`). */
export const SUGGESTION_CHORDS = ['Cmd+1', 'Cmd+2', 'Cmd+3', 'Cmd+4', 'Cmd+5', 'Cmd+6'] as const;

/** A session reply box's chords (SessionReply.tsx, QuestionList.tsx, EditFrom.tsx): ⌘⏎ sends or
 *  answers, ⌥⌘⏎ sends and marks done once the turn finishes without follow-up, ⌃⏎ sends now into
 *  a running turn, ⌥⏎ hands a `!` command to the session's shell, ⌘. stops a running turn, and
 *  ⌘⌫ denies a waiting call when nothing is typed. */
export const REPLY_CHORDS = { send: 'Cmd+Enter', sendDone: 'Alt+Cmd+Enter', sendNow: 'Ctrl+Enter', queue: 'Alt+Enter', stop: 'Cmd+.', deny: 'Cmd+Backspace' } as const;

/** ⌥⌘0 to ⌥⌘9 switch projects, in the main window and the quick panel alike. */
export const PROJECT_CHORDS = ['Alt+Cmd+0', 'Alt+Cmd+1', 'Alt+Cmd+2', 'Alt+Cmd+3', 'Alt+Cmd+4', 'Alt+Cmd+5', 'Alt+Cmd+6', 'Alt+Cmd+7', 'Alt+Cmd+8', 'Alt+Cmd+9'] as const;

/** The project digit pressed by `PROJECT_CHORDS` (0–9), or null. */
export function projectChordDigit(e: Key): number | null {
  const index = PROJECT_CHORDS.findIndex((chord) => chordPressed(chord, e));
  return index >= 0 ? index : null;
}

/** Which suggested reply a key sends (its place in the list), or none for any other key. */
export function suggestionChord(e: Key): number | null {
  const index = SUGGESTION_CHORDS.findIndex((chord) => chordPressed(chord, e));
  return index >= 0 ? index : null;
}

// Snoozing has a chord for each of its times, ⌃⌘1 to ⌃⌘7 (snooze.ts `SNOOZE_CHORDS`), and ⌃⌘8 for
// the time suggested for a session (`SUGGESTED_CHORD`), which its menu shows beside them. The
// keys for getting from one session to the next are queue.ts `QUEUE_CHORDS`, written the same
// way.
const CTRL_CMD = 'Ctrl+Cmd+';

declare global {
  interface Window {
    /** The chords, in a preview (scripts/preview.sh), whose checks hold the menus to them. */
    __CODEALONG_CHORDS__?: { session: typeof CHORDS; snooze: readonly string[] };
  }
}
// A browser check reads them here rather than keeping a copy, which goes stale as a key is added.
if (inPreview) window.__CODEALONG_CHORDS__ = { session: CHORDS, snooze: SNOOZE_CHORDS };

/** Whether ⌃⌘ with this key is one of the chords: an action's letter, or a snooze's digit. */
export function chordLetter(key: string): boolean {
  return Object.values(CHORDS).includes(CTRL_CMD + key.toUpperCase()) || snoozeChordIndex(key) >= 0;
}

type Item = MenuAction | MenuGroup;

/** The time ⌃⌘ with a digit snoozes a session, or your review of a PR, to (snooze.ts
 *  `SNOOZE_CHORDS`), as its Snooze menu has it now; none for one that can't be snoozed, or a key
 *  that isn't one of them. */
function snoozeChorded(actions: SessionActions | SessionsActions | LaneActions | LanesActions | PrActions | PrsActions, key: string): MenuAction | null {
  const snooze = 'snooze' in actions ? actions.snooze : undefined;
  return snooze ? timeChorded(snooze, key) : null;
}

/** The action a key runs among a session's or worktree's (or several sessions'), by the key as
 *  typed, when it applies to them now: the letter alone (`KEYS`), or with `chord` the letter
 *  pressed with ⌃⌘ (`CHORDS`). */
export function keyed(actions: SessionActions | SessionsActions | LaneActions | LanesActions | PrsActions, key: string, chord = false): { id: string; action: MenuAction } | null {
  const snooze = chord ? snoozeChorded(actions, key) : null;
  if (snooze) return { id: 'snooze', action: snooze };
  const letter = key.toUpperCase();
  const id = chord ? Object.keys(CHORDS).find((name) => CHORDS[name as keyof typeof CHORDS] === CTRL_CMD + letter) : Object.keys(KEYS).find((name) => KEYS[name as keyof typeof KEYS] === letter);
  const it = id ? (actions as Record<string, Item | undefined>)[id] : undefined;
  return id && it && !('items' in it) ? { id, action: it } : null;
}

/** The action a chord runs among a session's (`CHORDS`), when it applies to the session now:
 *  for the windows that show one session with a box to answer it, where letters are typed. */
export function chorded(actions: SessionActions, e: Pick<KeyboardEvent, 'key' | 'code' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>): MenuAction | null {
  const snooze = modsHeld(e, 'Ctrl', 'Cmd') ? snoozeChorded(actions, e.key) : null;
  if (snooze) return snooze;
  const id = Object.keys(CHORDS).find((name) => chordPressed(CHORDS[name as keyof typeof CHORDS] ?? '', e));
  if (id === 'snooze') return autoSnoozeIn(actions.snooze);
  const it = id ? (actions as unknown as Record<string, Item | undefined>)[id] : undefined;
  return it && !('items' in it) ? it : null;
}

/** What a window that shows a PR waiting on your review as a card (PrCard.tsx) can do to it, by
 *  name, each once: the strip over its header shows them as buttons that say their keys, the
 *  chords run them (`PR_CHORDS`, `prChorded`), and its menu lays them out. One is missing when the
 *  window can't do it or the PR doesn't take it (approving a PR that doesn't ask for your review). */
export interface PrActions {
  /** Approves it, with what's in the box as the review's text. */
  approve?: MenuAction;
  /** Comments on it with what's in the box, which must say something. */
  comment?: MenuAction;
  /** Asks for changes, with what's in the box, which must say something. */
  changes?: MenuAction;
  /** Review with…'s choices, the Auto one first where there's a choice (review.ts). */
  review?: MenuGroup;
  /** Snooze review's times (snooze.ts `reviewSnoozeMenu`). */
  snooze?: MenuGroup;
  /** The auto-snooze choice for this PR (`snooze.ts` `autoPrSnooze`), shown on its split Snooze button. */
  autoSnooze?: AutoSnooze;
  github: MenuAction;
}

/** A PR card's chords, written as `CHORDS` are. ⌘⏎ approves and goes on, as it sends a session's
 *  message and goes on; ⌥⌘⏎ comments; ⌃⌘R starts a review (Rename on a session, which a PR has
 *  no name for); ⌃⌘G opens it on GitHub. Asking for changes has no chord: it's not one to press
 *  by mistake. Snoozing has ⌃⌘1 to ⌃⌘7, as a session's does. */
export const PR_CHORDS: Partial<Record<keyof PrActions, string>> = { approve: 'Cmd+Enter', comment: 'Alt+Cmd+Enter', snooze: AUTO_SNOOZE_CHORD, review: 'Ctrl+Cmd+R', github: 'Ctrl+Cmd+G' };

/** Which of a PR card's actions a key is the chord of (`PR_CHORDS`, and the snooze digits),
 *  whether or not it applies to the PR now. */
export function prChordOf(e: Pick<KeyboardEvent, 'key' | 'code' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>): keyof PrActions | null {
  if (modsHeld(e, 'Ctrl', 'Cmd') && snoozeChordIndex(e.key) >= 0) return 'snooze';
  return (Object.keys(PR_CHORDS) as (keyof PrActions)[]).find((n) => chordPressed(PR_CHORDS[n] ?? '', e)) ?? null;
}

/** The action a chord runs among a PR card's (`PR_CHORDS`, and the snooze digits), when it
 *  applies to the PR now. Review with runs its first choice; ⇧⌘H runs Auto snooze. */
export function prChorded(actions: PrActions, e: Pick<KeyboardEvent, 'key' | 'code' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>): MenuAction | null {
  const name = prChordOf(e);
  if (name === 'snooze') return modsHeld(e, 'Ctrl', 'Cmd') ? snoozeChorded(actions, e.key) : autoSnoozeIn(actions.snooze);
  const it = name ? actions[name] : undefined;
  if (!it) return null;
  if ('items' in it) {
    const first = it.items.find((x) => x !== 'separator' && !('items' in x));
    return first && first !== 'separator' && !('items' in first) ? first : null;
  }
  return 'run' in it ? it : null;
}
