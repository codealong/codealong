// The choice of a bot's ask that merges a PR (bots/merge.rs, `AskMerge`), in Codealong's own words:
// the bot's label says what it calls the choice, and these say what picking it does, from what
// GitHub said as the bot asked (repo, number, title, head, method), so a merge never hides behind
// a label such as "Continue". The card (ui/BotMergeChoice.tsx) reads the PR's merge box from
// GitHub as it shows (`mergeBoxSoon`), to say so in place of its button when the PR has merged,
// closed or moved on since; whether it may merge is GitHub's say again at the click, in the engine.

import { mergeBox } from './api';
import { METHOD } from './merge';
import { boundedSet } from './ui/replyWays';
import type { AskMerge, MergeBox } from './types';

/** A commit's id as the card shows it. */
export const shortHead = (oid: string): string => oid.slice(0, 7);

/** The button's words: GitHub's own for the method, or the queue where the base merges through one. */
export function mergeButton(m: Pick<AskMerge, 'number' | 'method' | 'queue'>): string {
  if (m.queue || !m.method) return `Add #${m.number} to the merge queue`;
  return `${METHOD[m.method].button} #${m.number}`;
}

/** What the button says while GitHub is at it. */
export function mergeWorking(m: Pick<AskMerge, 'queue' | 'method'>): string {
  return m.queue || !m.method ? 'Adding to the queue…' : 'Merging…';
}

/** What picking it does, in a line: the PR as GitHub named it, the commit it merges, and how. */
export function mergeWhat(m: Pick<AskMerge, 'repo' | 'number' | 'head' | 'method' | 'queue'>): string {
  const how = m.queue || !m.method ? 'Through its merge queue' : METHOD[m.method].label;
  return `${m.repo}#${m.number} at ${shortHead(m.head)} · ${how}`;
}

/** The terms it merges on, under the line: GitHub's say at your click, under your own sign-in. */
export function mergeTerms(m: Pick<AskMerge, 'noReview' | 'queue'>): string {
  const review = m.noReview ? 'no review needed here' : 'still approved';
  return `At your click, under your GitHub sign-in, if it's at that commit, ${review}, and its required checks passed${m.queue ? '; the queue runs them again' : ''}.`;
}

/** Why the card offers no button: the PR merged, closed or moved on since the bot asked, as
 *  GitHub's box has it now. None while it's as asked. */
export function staleOf(m: Pick<AskMerge, 'number' | 'head'>, box: Pick<MergeBox, 'state' | 'head'> | null): string | null {
  if (!box) return null;
  if (box.state === 'MERGED') return `#${m.number} has merged since it asked.`;
  if (box.state === 'CLOSED') return `#${m.number} was closed since it asked.`;
  if (box.head && box.head.toLowerCase() !== m.head.toLowerCase()) return `#${m.number} has moved on to ${shortHead(box.head)} since it asked at ${shortHead(m.head)}.`;
  return null;
}

/** Whether `picked` (an answer's picks) picked the ask's merge. */
export function pickedMerge(m: Pick<AskMerge, 'option'> | null | undefined, picked: readonly string[] | undefined): boolean {
  return !!m && !!picked?.includes(m.option);
}

/** How long a box read for a card serves the next card of the same ask: the notch, the waiting
 *  window and the main window each show it, and GitHub needn't be asked three times. */
const FRESH_MS = 60_000;
/** The reads kept, the latest few: one a window shows again a minute on is read again anyway. */
const KEPT = 32;
const read = new Map<string, { at: number; box: Promise<MergeBox> }>();

/** The PR's merge box, read once a minute at most for every card of an ask that merges it at
 *  `head`: an ask at another head is another card, read for itself. */
export function mergeBoxSoon(repo: string, number: number, head: string, now = Date.now()): Promise<MergeBox> {
  const key = `${repo}#${number}@${head}`;
  const kept = read.get(key);
  if (kept && now - kept.at < FRESH_MS) return kept.box;
  const box = mergeBox(repo, number);
  boundedSet(read, key, { at: now, box }, KEPT);
  // A read that failed isn't kept: the next card asks again.
  box.catch(() => read.delete(key));
  return box;
}
