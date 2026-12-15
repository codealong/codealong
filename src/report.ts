// How a window says how something went: the main window with a toast, the bar with a note on
// the pill it came from, the quick panel with a line under its input, a desktop card with a note
// on the card. Shared code (menus.ts, open.ts) takes a window's `Report` rather than knowing
// which window it's in; what's deep inside a window finds it as `WindowReport`.

import { createContext, useMemo } from 'react';
import { useLatest } from './latest';

export interface Report {
  /** What went wrong. */
  error: (message: string) => void;
  /** What happened, when it's worth saying. */
  info: (message: string) => void;
  /** Shows that `work` is under way while it takes a moment (the main window's spinner). */
  busy?: <T>(label: string, work: Promise<T>) => Promise<T>;
}

/** The window's `Report`, for what's deep inside it and has no other way to say how a click went:
 *  a file a conversation names (fileActions.tsx). The main window gives its toasts (App.tsx), a
 *  session's panel the report of the window it's in (SessionPanel.tsx); where nothing gives one,
 *  what went wrong is said beside what was clicked. */
export const WindowReport = createContext<Report | null>(null);

/** `report` as one that's the same object from render to render and says what the latest
 *  render's says: a card's is made afresh each time (cardHost.ts), and a context given a new
 *  value renders everything that reads it again, memoized Markdown included. */
export function useSteadyReport(report: Report | undefined): Report | null {
  const latest = useLatest(report);
  const has = report !== undefined;
  return useMemo(() => (has ? { error: (m: string) => latest.current?.error(m), info: (m: string) => latest.current?.info(m) } : null), [has, latest]);
}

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
