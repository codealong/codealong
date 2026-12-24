// How a window says how something went: the main window with a toast, the bar with a note on
// the pill it came from, the quick panel with a line under its input, a desktop card with a note
// on the card. Shared code (menus.ts, open.ts) takes a window's `Report` rather than knowing
// which window it's in; what's deep inside a window finds it as `WindowReport`.

import { createContext } from 'react';

export interface Report {
  /** What went wrong. */
  error: (message: string) => void;
  /** What happened, when it's worth saying. */
  info: (message: string) => void;
  /** Offer to undo a reversible change in the main window. */
  undo?: (action: { message: string; icon?: string; undo: () => void }) => void;
  /** Shows that `work` is under way while it takes a moment (the main window's spinner). */
  busy?: <T>(label: string, work: Promise<T>) => Promise<T>;
}

/** Says how something went where the one message can be either: a summary of several, say, some of
 *  which failed. */
export function reportHow(report: Report, message: string, wrong: boolean): void {
  (wrong ? report.error : report.info)(message);
}

/** The window's `Report`, for what's deep inside it and has no other way to say how a click went:
 *  a file a conversation names (fileActions.tsx). The main window gives its toasts (App.tsx).
 *  Where nothing gives one, what went wrong is said beside what was clicked: the windows that
 *  show a session as a card report on the bar's pill for it (cardHost.ts), which a kept
 *  session's window, or a hidden bar, would leave unseen. */
export const WindowReport = createContext<Report | null>(null);

/** An error as the sentence to show: commands reject with the engine's words, and an `Error`
 *  prints with "Error: " in front. */
export function errorText(e: unknown): string {
  return String(e).replace(/^Error: /, '');
}

/** What the engine says of a read from GitHub that couldn't reach it, whatever `gh` said (github
 *  lib.rs `DIDNT_ANSWER`): a PR's details, whose reads all fail for it together, say it once. */
export const GITHUB_DIDNT_ANSWER = "GitHub didn't answer.";

/** Whether an error is GitHub not answering, rather than its saying no to what was asked. */
export function githubDidntAnswer(error: string | undefined): boolean {
  return error === GITHUB_DIDNT_ANSWER;
}
