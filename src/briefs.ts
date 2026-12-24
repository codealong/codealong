// The prompt a session was started with, where you didn't write it (ui/MessageCard.tsx
// `BriefCard`): Codealong's, for its review of a PR, or another session's agent's, for its helper
// or a session it started. A harness records each as a prompt of yours, and it's long (5,700
// characters at the median), so drawn as your bubble it was a wall of words you never typed, ahead
// of what the session did.

import type { Session, TranscriptItem } from './types';

export type Brief =
  /** Codealong's: the PR to review, and the files it gave with it, as Markdown links to them. */
  | { by: 'codealong'; pr: { number: number; title: string; url: string }; files: string[] }
  /** Another session's agent's, by that session's key. */
  | { by: 'session'; key: string };

/** How Codealong opens a review's first prompt (autoreview/format.rs `first_prompt`): the PR's own
 *  link is the line's last after a quote, since a title can have one of its own in it. */
const REVIEW = /^Review pull request #(\d+) in \S+, “([^\n]*)” \((https:\/\/[^\s)]+)\)/;
/** A file kept with Codealong's own, as a prompt names one. */
const FILE = /\[[^\]\n]+\]\(files\/[^\s)]+\)/g;

/** Whose brief `opening` is, the first thing in the record of `s`; null when it's yours: a session
 *  you started, a fork of one, or a review's from a build that words it another way. */
export function briefOf(s: Pick<Session, 'helper' | 'origin'>, opening: TranscriptItem | undefined): Brief | null {
  if (opening?.kind !== 'you' || opening.input != null || opening.withdrawn) return null;
  if (s.helper?.pr) {
    const m = REVIEW.exec(opening.text);
    return m ? { by: 'codealong', pr: { number: Number(m[1]), title: m[2], url: m[3] }, files: [...new Set(opening.text.match(FILE) ?? [])] } : null;
  }
  // By who started it, not whose helper it is now: one you started and then put under a bot is the
  // bot's helper, with your own prompt, and one that was another session's keeps that one's brief.
  return s.origin?.how === 'started' ? { by: 'session', key: s.origin.key } : null;
}
