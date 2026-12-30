// Pull request details, reviews, drafts, merge box, nudges, and file diffs.

import type { MergeBox, MergeOp, PrDetail, PrItem, Reviewed, Since, SnoozeWake, Verdict, WrittenReview, YourReview } from '../types';
import { appCall, serverCall, inTauri } from './core';
import { NONE_CHOSEN, type Done, type HelpersChosen } from './sessions';

/** Turns telling a PR's primary session what happens on it on or off for that PR (nudges.rs),
 *  by its key (`owner/name#number`). The board that follows says so (`PrItem.nudge`). */
export async function setPrNudge(key: string, on: boolean): Promise<void> {
  if (!inTauri) return;
  await serverCall('set_pr_nudge', { key, on });
}

/** Starts or stops watching a PR, by its key: its nudge then tells of everything (prlinks.rs
 *  `set_watch`). The board that follows says so (`PrItem.watched`). */
export async function setPrWatch(key: string, on: boolean): Promise<void> {
  if (!inTauri) return;
  await serverCall('set_pr_watch', { key, on });
}

/** Makes a session the PR's primary one, the one a nudge tells (prlinks.rs `set_primary`), by
 *  their keys. The board that follows says so (`PrItem.primary`). */
export async function setPrPrimary(key: string, session: string): Promise<void> {
  if (!inTauri) return;
  await serverCall('set_pr_primary', { key, session });
}

/** Snoozes your review of PRs (`owner/name#number`) until `until`, or wakes them now with null.
 *  Returns the time of the board that shows it, as `markSeen` does; windows snooze through
 *  ahead.ts. */
export async function snoozeReviews(keys: string[], until: number | null, wake?: SnoozeWake): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await serverCall('snooze_reviews', { keys, until, ...(wake && { wake }) })) ?? null;
}

/** A PR's description, reviews and changed files. */
export async function prDetail(repo: string, number: number): Promise<PrDetail> {
  if (!inTauri) throw new Error('PR details need the app.');
  return serverCall('pr_detail', { repo, number });
}

/** A picture a PR's description shows from a file in a repo on GitHub, which the window couldn't
 *  load itself, read with your GitHub sign-in and kept here (prpictures.rs): its name among the
 *  kept images, which `imageUrl` loads. */
export async function prPicture(url: string): Promise<string> {
  if (!inTauri) throw new Error('Pictures in a private repo need the app.');
  return serverCall('pr_picture', { url });
}

/** What changed on a PR's branch from commit `from` to `to` (github.rs `since`). */
export async function prSince(repo: string, from: string, to: string): Promise<Since> {
  if (!inTauri) throw new Error('PR changes need the app.');
  return serverCall('pr_since', { repo, from, to });
}

/** Posts `text`, your `answers` (by question) to what the PR asks you as the window shows them, as
 *  your comment on it, and puts the questions away (pranswers.rs). */
export async function answerPr(pr: string, answers: Record<string, string>, text: string): Promise<void> {
  if (!inTauri) return;
  await serverCall('answer_pr', { pr, answers, text });
}

/** Puts questions a PR asks you away, by their words: dismissed, which nobody is told, or, with
 *  `answers`, answered by a review you gave (none in it for words of your own). */
export async function settlePrQuestions(pr: string, questions: string[], answers?: Record<string, string>): Promise<void> {
  if (!inTauri) return;
  await serverCall('settle_pr_questions', { pr, questions, ...(answers && { answers }) });
}

/** The reviews Codealong's agent wrote of a PR, the latest first (autoreview.rs `written`). */
export async function prAgentReviews(key: string): Promise<WrittenReview[]> {
  if (!inTauri) return [];
  return serverCall('pr_agent_reviews', { key });
}

/** A PR the board doesn't list, for a link to it: what GitHub says of it, with the worktrees and
 *  sessions here that worked on it. */
export async function prCard(repo: string, number: number): Promise<PrItem> {
  if (!inTauri) throw new Error('PR details need the app.');
  return serverCall('pr_card', { repo, number });
}

/** A commit's page on GitHub, by its hash as written in a conversation about the worktree in
 *  `folder`: refused, saying so, while the commit is only on this machine. */
export async function commitPage(folder: string, repo: string, sha: string): Promise<string> {
  if (!inTauri) return `https://github.com/${repo}/commit/${sha}`;
  return serverCall('commit_page', { folder, repo, sha });
}

/** Which of a PR's comments ask for a change, by comment id, from Jev. Empty while that's off. */
export async function prCommentAsks(title: string, project: string | null, comments: { id: string; author: string; body: string; path: string | null }[]): Promise<Record<string, number>> {
  if (!inTauri || comments.length === 0) return {};
  return (await serverCall('pr_comment_asks', { title, project, comments })) ?? {};
}

/** Reviews a PR as you: approves it, comments on it or asks for changes, with `body` as the
 *  review's text (a comment or a request for changes needs some). With a draft review of yours
 *  on it, that's what's submitted, `body` going before its text. */
export async function reviewPr(repo: string, number: number, verdict: Verdict, body: string, agents = false): Promise<Reviewed> {
  if (!inTauri) throw new Error('Reviewing needs the app.');
  // An engine from before drafts were submitted answers nothing. With `agents`, the agent's review
  // is what's submitted, `body` before it (autoreview.rs `submit_now`).
  return (await serverCall('review_pr', { repo, number, verdict, body, agents })) ?? { draft: null };
}

/** Hands a PR of yours' latest agent review to its primary session (autoreview.rs
 *  `send_now`). */
export async function sendAgentReview(key: string): Promise<void> {
  if (!inTauri) throw new Error('Sending a review needs the app.');
  await serverCall('send_agent_review', { key });
}

/** Starts Codealong's own review of a PR now, as Review with… asks (autoreview.rs `review_now`):
 *  on `account`, else on the reviewer Settings names. */
export async function reviewNow(key: string, account: string | null): Promise<void> {
  if (!inTauri) throw new Error('Reviewing needs the app.');
  await serverCall('review_pr_now', { key, account });
}

/** Tries a PR's agent review that didn't get done again (autoreview.rs `again`): posts a review
 *  that wasn't posted, else reviews the PR again. Resolves with what it did, in a sentence. */
export async function reviewAgain(key: string): Promise<string> {
  if (!inTauri) throw new Error('Reviewing needs the app.');
  return serverCall('review_pr_again', { key });
}

/** Your review of a PR on GitHub: your draft with its comments, and the agent's you submitted. */
export async function prDraft(repo: string, number: number): Promise<YourReview> {
  if (!inTauri) return { draft: null, submitted: null };
  return (await serverCall('pr_draft', { repo, number })) ?? { draft: null, submitted: null };
}

/** Gives your draft review of a PR the text `text`. */
export async function editDraft(repo: string, number: number, text: string): Promise<void> {
  if (!inTauri) throw new Error('Editing a review needs the app.');
  await serverCall('edit_draft', { repo, number, text });
}

/** Gives a comment of your draft review the text `body`. */
export async function editDraftComment(id: string, body: string): Promise<void> {
  if (!inTauri) throw new Error('Editing a review needs the app.');
  await serverCall('edit_draft_comment', { id, body });
}

/** Takes a comment out of your draft review. */
export async function dropDraftComment(id: string): Promise<void> {
  if (!inTauri) throw new Error('Editing a review needs the app.');
  await serverCall('drop_draft_comment', { id });
}

/** What a PR's merge box offers you, as GitHub's has it. */
export async function mergeBox(repo: string, number: number): Promise<MergeBox> {
  if (!inTauri) throw new Error('Merging needs the app.');
  return serverCall('merge_box', { repo, number });
}

/** What the merge box's act did: what GitHub couldn't do after (a branch that stayed), and for a
 *  merge, the time of the first board that shows the PR merged. For Merge and done…, what marking
 *  its session done said, or why it wasn't done. */
export interface MergeDone {
  note: string | null;
  shownAt: number | null;
  done?: Done;
  doneError?: string;
}

/** Does what the merge box asked to PR `number` of `repo` (node id `id`) as you, once GitHub has
 *  done it, and with `done` (Merge and done…) marks that session done once it's merged. A merge
 *  goes through ahead.ts `mergeAhead`, which shows it at once. */
export async function mergePr(repo: string, number: number, id: string, op: MergeOp, done?: string, helpers: HelpersChosen = NONE_CHOSEN): Promise<MergeDone> {
  if (!inTauri) throw new Error('Merging needs the app.');
  return serverCall('merge_pr', { repo, number, id, op, done: done ?? null, endHelpers: helpers.end, keepHelpers: helpers.keep });
}

export async function reviewInCodex(url: string): Promise<void> {
  if (!inTauri) return;
  await appCall('review_in_codex', { url });
}

/** What opening one of a PR's changed files in your editor asks (prdiff.rs `Ask`). */
export interface PrFileAsk {
  /** The PR, `owner/name#number`. */
  pr: string;
  path: string;
  /** Its path before a rename. */
  previous?: string | null;
  status: string;
  /** As a diff beside where its branch began, or the file at `line` in the worktree that holds the PR. */
  how: 'diff' | 'file';
  line?: number | null;
  /** The commit a diff's side before is read at in place of where its branch began: the one your
   *  last review was of, while Changes shows what changed since (`path`, `previous` and `status`
   *  are then the comparison's). */
  since?: string | null;
}

/** Opens one of a PR's changed files in your editor (prdiff.rs): it can wait on GitHub for the
 *  file's two sides. */
export async function openPrFile(ask: PrFileAsk): Promise<void> {
  if (!inTauri) return;
  await appCall('open_pr_file', { ask });
}
