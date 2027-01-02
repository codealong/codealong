// Where a PR stands, as the PRs view and the PR panel show it: a pill for its review, one for
// its checks, and one for anything else that keeps GitHub from merging it. When nothing does,
// they fold into a single "Ready to merge". The PRs view also flags the rows that are your move.

import { absolute, count } from './format';
import { READ_TAG } from './markdownHtml';
import type { AutoReview, Checks, LastReview, Merge, NudgeAbout, PrAsked, PrComment, PrDeploy, PrimaryBy, PrItem, PrState, PrStopped, StaleApproval, TeamAsk, Turn } from './types';

/** A pill's color: green for approved and passing, amber for what needs you, red for failing. */
export type PrTone = 'ready' | 'pass' | 'attn' | 'alert' | 'plain' | 'quiet' | 'merged';

export interface PrPill {
  key: 'ready' | 'review' | 'stale' | 'checks' | 'merge' | 'state';
  tone: PrTone;
  icon: string | null;
  text: string;
  /** What it says in a row short of room: `3` for `3 failing`, or nothing beside its icon. */
  short: string | null;
  title: string;
}

/** What the pills read: a worktree's PR or a PRs-view item. */
export interface PrFacts {
  state: PrState;
  checks: Checks;
  merge: Merge;
  /** A PRs-view item's automatic review: one the agent is still on reads so in place of
   *  Review requested or Awaiting review. */
  autoReview?: AutoReview;
  base?: string | null;
  /** Whose reviews it waits on, yours and others': Review requested while anyone's is asked
   *  for, Awaiting review while nobody's is. */
  reviewRequested?: boolean;
  reviewersAsked?: string[];
  /** The commit it's at, which says whether an approval of the agent's is of it (`agentApproves`),
   *  and whether yours is (`yourReview`). */
  headOid?: string;
  /** The review you last gave it, and whether it's yours, which you don't review (`yourReview`). */
  lastReview?: LastReview;
  mine?: boolean;
  /** Approved only by approvals of an earlier commit (`staleWords`). */
  staleApproval?: StaleApproval;
  /** Whose move it is, where its review state doesn't say (`turnPill`). */
  turn?: Turn;
  /** What teammates' agents asked you about it (`questionPill`). */
  teamAsks?: TeamAsk[];
  /** What it asks you itself, with answers suggested (`askedPill`). */
  asked?: PrAsked;
  /** How far a merged one has gone toward production, where its repo records deploys
   *  (`mergedPill`). */
  deploy?: PrDeploy;
}

/** Your last review of a PR against the commit it's at (`PrItem.lastReview`): `current` when it's
 *  of that commit and still stands, which a dismissed one doesn't. Null without one, and on a PR
 *  of yours, which you don't review. */
export function yourReview(pr: Pick<PrFacts, 'lastReview' | 'headOid' | 'mine'>): { review: LastReview; current: boolean } | null {
  const r = pr.lastReview;
  if (!r || pr.mine) return null;
  return { review: r, current: r.state !== 'dismissed' && !!r.commit && r.commit === pr.headOid };
}

/** Your approval of the commit a PR's at, where that's your last review of it: Approve reads
 *  Approved, and another press is another approval. */
export function yourApproval(pr: Pick<PrFacts, 'lastReview' | 'headOid' | 'mine'>): LastReview | null {
  const y = yourReview(pr);
  return y?.current && y.review.state === 'approved' ? y.review : null;
}

/** Your approval of the commit a PR's at, or request for changes on it: what you'd do with it is
 *  said, so what an agent suggests you do no longer shows (PrBox.tsx). */
export function yourVerdictStands(pr: Pick<PrFacts, 'lastReview' | 'headOid' | 'mine'>): boolean {
  const y = yourReview(pr);
  return !!y?.current && (y.review.state === 'approved' || y.review.state === 'changes');
}

/** The commit your last review of a PR was of, where the PR has moved on from it: what its
 *  changes since are compared with (since.ts). Null where it's of the commit the PR's at, where
 *  either commit isn't known, and without one. */
export function reviewedBefore(pr: Pick<PrFacts, 'lastReview' | 'headOid' | 'mine'>): string | null {
  const y = yourReview(pr);
  return y && !y.current && y.review.commit && pr.headOid && y.review.commit !== pr.headOid ? y.review.commit : null;
}

/** What your last review of a PR said, by its commit (`You approved abc1234`), with its icon. */
export function yourReviewSaid(r: LastReview): { icon: string; says: string } {
  const at = r.commit ? r.commit.slice(0, 7) : 'it';
  return {
    approved: { icon: 'check', says: `You approved ${at}` },
    changes: { icon: 'alert', says: `You asked for changes on ${at}` },
    commented: { icon: 'message-circle', says: `You commented on ${at}` },
    dismissed: { icon: 'x', says: `Your review of ${at} was dismissed` },
  }[r.state];
}

/** Your last review of a PR in a sentence, for a pill's or chip's title: what it said, and
 *  whether it's of the commit the PR's at. Null without one. */
export function yourReviewNote(pr: Pick<PrFacts, 'lastReview' | 'headOid' | 'mine'>): string | null {
  const y = yourReview(pr);
  if (!y) return null;
  const { says } = yourReviewSaid(y.review);
  if (y.current) return `${says}, the commit it’s at.`;
  return y.review.commit && pr.headOid && y.review.state !== 'dismissed' ? `${says}, and it’s had commits since.` : `${says}.`;
}

/** Names as a sentence lists them: `ana`, `ana and ken`, `ana, ken and sam`. */
const listed = (names: string[]) => (names.length > 1 ? `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}` : names[0]);

/** A PR approved only before its latest commits, in a sentence, for its mark's and pill's titles:
 *  who approved which commit, and that GitHub still counts it even though Codealong holds it out of
 *  Ready to merge. Null for a PR that isn't approved, or is approved as it is. */
export function staleWords(pr: Pick<PrFacts, 'state' | 'staleApproval'>): string | null {
  const s = pr.state === 'approved' ? pr.staleApproval : undefined;
  if (!s) return null;
  const at = s.commit.slice(0, 7);
  const who = s.by.length > 0 ? listed(s.by) : 'A reviewer';
  if (s.by.length > 1) return `Approved before its latest commits: ${who} approved earlier ones, the latest ${at}. GitHub still counts the approvals, as the repo doesn’t dismiss them when commits come.`;
  return `Approved before its latest commits: ${who} approved ${at}. GitHub still counts the approval, as the repo doesn’t dismiss it when commits come.`;
}

/** A PR that asks for your review after you gave one: Re-review, saying what yours was and whether
 *  commits came since, and who asked. Null when it doesn't ask, or you hadn't reviewed it. */
function reReviewPill(pr: PrFacts): PrPill | null {
  if (!pr.reviewRequested || !isOpen(pr.state) || pr.state === 'draft') return null;
  const note = yourReviewNote(pr);
  if (!note) return null;
  const asked = reviewersWords(pr);
  return { key: 'review', tone: 'plain', icon: 'repeat', text: 'Re-review', short: null, title: `Your review is asked for again. ${note}${asked ? ` ${asked}.` : ''}` };
}

const isOpen = (state: PrState) => state !== 'merged' && state !== 'closed';

/** What teammates' agents asked you that nothing's been done about here, in words or on a card.
 *  Once the last is answered or put away, the PR has nothing of theirs left. */
export const openAsks = (pr: { teamAsks?: TeamAsk[] }): TeamAsk[] => pr.teamAsks ?? [];

/** The ones that wait on you now: not one a bot of yours is still drafting a reply to (model
 *  `TeamAsk::waits`). */
export const questions = (pr: { teamAsks?: TeamAsk[] }): TeamAsk[] => openAsks(pr).filter((a) => !a.draft?.holds);

/** Since when a question waits on you: since it was asked, or since your bot was done with it
 *  (model `TeamAsk::since`). */
export const askedSince = (a: TeamAsk): number => Math.max(a.at, a.draft?.at ?? 0);

/** Something is asked of you on it: your review, or an answer to a teammate's agent (model
 *  `PrItem::asks_you`). It waits on you for either, and is snoozed and dealt with alike. */
export function asksYou(pr: { reviewRequested?: boolean; teamAsks?: TeamAsk[] }): boolean {
  return !!pr.reviewRequested || questions(pr).length > 0;
}

/** Codealong's agent hasn't finished reviewing the PR's commit (autoreview.rs, `[reviews] auto`):
 *  it's out of what waits on you until it has, as a snoozed review is until its time (model.rs
 *  `PrItem::waits_on_review`). One a teammate's agent asked you about isn't: no review answers
 *  that. */
export function heldForAgent(pr: { autoReview?: { holds?: boolean }; teamAsks?: TeamAsk[] }): boolean {
  return !!pr.autoReview?.holds && questions(pr).length === 0;
}

/** Who asked, in words, as the engine says it (`TeamAsk::asker`). */
export const askerOf = (a: TeamAsk): string => (a.bot ? `${a.bot}, ${a.from}’s bot` : `${a.from}’s agent`);

/** What teammates' agents asked you about it, each on a line, for a title. */
const questionWords = (asks: TeamAsk[]) => asks.map((a) => `${askerOf(a)} asks: ${a.text}${a.draft?.text ? ` ${a.draft.name} drafted a reply.` : ''}`).join('\n');

/** The ones asked in words, to answer in yours: a card's show as the PR's own (`PrItem.asked`). */
export const wordedAsks = (pr: { teamAsks?: TeamAsk[] }): TeamAsk[] => (pr.teamAsks ?? []).filter((a) => !a.card);

/** A teammate's agent waits on your answer, ahead of where its review stands: someone's waiting
 *  for your words, which no review state says. */
export function questionPill(pr: PrFacts): PrPill | null {
  const asks = questions({ teamAsks: wordedAsks(pr) });
  if (!asks.length || !isOpen(pr.state)) return null;
  const drafted = asks.every((a) => a.draft?.text);
  const one = drafted ? 'Reply drafted' : 'Question';
  const many = drafted ? `${asks.length} replies drafted` : `${asks.length} questions`;
  return reviewPillOf('attn', asks.length === 1 ? one : many, questionWords(asks), 'help');
}

/** The PR asks you something its review doesn't answer, over its box (PrAsked.tsx): a teammate's
 *  agent's card, or questions the agent that reviewed it found with answers suggested. It goes
 *  before what the agent makes of the PR, which says nothing of it: one approved with it open is a
 *  decision nobody made. */
export function askedPill(pr: PrFacts): PrPill | null {
  const a = pr.asked;
  // Retire after v0.70 alongside `PrAsked::bot`: older peers on v0.68–v0.69 could send a bot-only
  // `PrAsked` with no PR questions.
  if (!a || !isOpen(pr.state) || !a.questions?.length) return null;
  const n = plural(a.count, 'question');
  if (a.from) return reviewPillOf('attn', n, `${a.from.name} asks you ${n} about it, with answers to pick from`, 'help');
  return reviewPillOf('attn', 'Answers ready', `It asks you ${n}. The agent that reviewed it suggests answers`, 'help');
}

/** A bot of yours is drafting a reply to a question on a PR nothing else has wait on you: it's
 *  yours once there's a draft, or ten minutes after it was asked. */
function draftingPill(pr: PrFacts): PrPill | null {
  const by = pr.teamAsks?.find((a) => a.draft?.holds);
  if (!by || !isOpen(pr.state) || pr.reviewRequested) return null;
  return reviewPillOf('plain', 'Drafting a reply', `${askerOf(by)} asks: ${by.text}\n${by.draft?.name} is drafting a reply for you to post`, 'robot');
}

/** Codealong's agent is reviewing the commit the PR is at: one it holds out of what waits on you
 *  (`heldForAgent`), or a round under way on that commit, which on a PR of yours (`[reviews.own]`)
 *  holds nothing, since nothing of yours waits on it. A board's Kanban has it in Validating. */
export function agentReviewing(pr: Pick<PrFacts, 'autoReview' | 'headOid'>): boolean {
  return heldForAgent(pr) || reviewUnderWay(pr);
}

/** A round of Codealong's agent's review is under way on the commit the PR is at: not one queued,
 *  nor one held for a commit it hasn't started on yet. */
export function reviewUnderWay(pr: Pick<PrFacts, 'autoReview' | 'headOid'>): boolean {
  const a = pr.autoReview;
  return a?.stage === 'reviewing' && !!pr.headOid && a.head === pr.headOid;
}

type AgentFacts = Pick<PrFacts, 'state' | 'reviewRequested' | 'autoReview' | 'headOid' | 'teamAsks'>;

/** Codealong's agent approves the commit someone else's PR is at, and the PR waits on your review:
 *  what's asked of you is a sign-off (autoreview.rs `approved`). */
export function agentApproves(pr: AgentFacts): boolean {
  const a = pr.autoReview;
  return !!a?.approves && !a.holds && a.approves === pr.headOid && !!pr.reviewRequested && isOpen(pr.state);
}

/** The commit, short, the agent approved before the PR's author pushed again, while the commits
 *  since hold the PR out of what waits on you for their review (`heldForAgent`): not yet yours to
 *  sign off, as only what you can act on waits on you. Null otherwise. */
export function approvedBefore(pr: AgentFacts): string | null {
  const a = pr.autoReview;
  return a?.approves && a.holds && a.approves !== pr.headOid && pr.reviewRequested && isOpen(pr.state) ? a.approves.slice(0, 7) : null;
}

const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? '' : 's'}`;

/** GitHub says it can be merged now: the reviews the repo requires, passing checks and no conflicts,
 *  and not resting only on approvals of an earlier commit (`staleWords`). Only GitHub can say so;
 *  approved with passing checks can still conflict with its base. */
export function prReady(pr: PrFacts): boolean {
  return isOpen(pr.state) && pr.state !== 'draft' && pr.merge === 'clean' && pr.checks.failed === 0 && pr.checks.pending === 0 && !staleWords(pr);
}

const reviewPillOf = (tone: PrTone, text: string, title: string, icon: string | null = null): PrPill => ({ key: 'review', tone, icon, text, short: null, title });

/** Where Codealong's agent stands on a PR that waits on your review: approving the commit it's at,
 *  so it's yours to sign off; re-reviewing the commits pushed after one it approved; or reviewing
 *  it. Either of the last two holds it out of what waits on you. It says more to you than GitHub's
 *  verdict, another reviewer's approval or a request for changes the agent submitted for you
 *  before (which GitHub keeps until you approve), and shows beside Ready to merge. */
function agentPill(pr: PrFacts): PrPill | null {
  const yours = yourReviewNote(pr);
  if (agentApproves(pr)) return reviewPillOf('pass', 'Agent approves', `Codealong’s agent approves ${pr.autoReview?.approves?.slice(0, 7)}: it waits on your sign-off${yours ? `. ${yours}` : ''}`);
  const before = approvedBefore(pr);
  if (before) return reviewPillOf('plain', 'Agent re-reviewing', `${rereviewWords(before)}: it waits on your sign-off once the agent approves them`, 'hourglass');
  if (heldForAgent(pr) && isOpen(pr.state)) return reviewPillOf('plain', 'Agent reviewing', 'Codealong’s agent is reviewing it: it waits on your review once that’s done');
  return null;
}

/** Whose move it is where the review state doesn't say (`PrItem.turn`, board.rs `turn_of`), in
 *  place of what it would say: GitHub keeps a request for changes until its reviewer approves or
 *  dismisses it, so on a PR of yours whose fixes are in, Changes requested read as yours to do long
 *  after it was theirs (2026-10-22). Amber is your move, grey theirs. */
export function turnPill(pr: PrFacts): PrPill | null {
  const t = pr.turn;
  if (!t || !isOpen(pr.state) || pr.state === 'draft') return null;
  const since = t.since ? ` (${absolute(t.since)})` : '';
  const who = listed([t.who, ...(t.also ?? [])]);
  const stands = 'GitHub keeps a request for changes until its reviewer approves.';
  switch (t.kind) {
    case 'replyNeeded':
      return reviewPillOf('attn', 'Reply needed', `Commits came after ${who} asked for changes${since}, and nobody has said so on it. GitHub tells a reviewer of a comment or a review request, not of a push: say what changed, or ask for a review again.`);
    case 'rereviewAsked':
      return reviewPillOf('plain', 'Re-review asked', `Waiting on ${who}, who asked for changes: asked to review it again, or written to since${since}. ${stands}`);
    case 'reviewerReplied':
      return reviewPillOf('attn', 'Reviewer replied', `${who} asked for changes, then wrote again${since}: your move. ${stands}`);
    case 'authorReplied':
      return reviewPillOf('attn', 'Author replied', `${who} wrote${since} after your last review or comment: your move.`);
    case 'assigned':
      return reviewPillOf('attn', 'Assigned', `${who} assigned you${since} after your last review: your move. It waits on your review until you give one, as a request for it would.`);
    case 'other':
      return null;
  }
}

function reviewPill(pr: PrFacts): PrPill {
  const pill = reviewPillOf;
  // A draft that asks for your review is reviewed too ([reviews] drafts): where the agent stands
  // says more than Draft, which its chip's icon still says.
  const agent = questionPill(pr) ?? askedPill(pr) ?? agentPill(pr) ?? draftingPill(pr);
  if (agent) return agent;
  const turn = turnPill(pr);
  if (turn) return turn;
  // Asked for again after you gave yours, which says more than who it waits on or that it's
  // approved, your approval perhaps.
  const again = reReviewPill(pr);
  if (again) return again;
  const yours = yourReviewNote(pr);
  switch (pr.state) {
    case 'draft':
      return pill('quiet', 'Draft', 'A draft: not ready for review yet');
    case 'changes':
      return pill('attn', 'Changes requested', 'A reviewer asked for changes');
    case 'approved': {
      const and = yours ? `. ${yours}` : '';
      if (pr.merge === 'blocked') return pill('pass', 'Approved', `Approved, but something the repo requires still holds back the merge${and}`);
      if (pr.merge === 'unknown') return pill('pass', 'Approved', `Approved. GitHub hasn't said yet whether it can merge${and}`);
      return pill('pass', 'Approved', `Approved${and}`);
    }
    default:
      const asked = reviewersWords(pr);
      if (asked) return pill('plain', 'Review requested', asked);
      return pill('plain', 'Awaiting review', 'Not approved yet, and nobody is asked to review it');
  }
}

/** An approved PR's approvals are all of an earlier commit (`staleWords`): it goes after Approved. */
function stalePill(pr: PrFacts): PrPill | null {
  const title = staleWords(pr);
  return title ? { key: 'stale', tone: 'attn', icon: 'history', text: 'Stale approval', short: '', title } : null;
}

/** Why a PR the agent approved before its author pushed again is held. */
const rereviewWords = (before: string) => `Codealong’s agent approved ${before} and reviews the commits since`;

/** Where a PR's review stands, as its chip marks it after its number (primitives.tsx PrChip):
 *  what the chip's color can't tell apart, an approved PR being as green as an open one. `tone`
 *  is the chip's checks' (`.ca-checks.is-…`). */
export interface ReviewMark {
  key: 'asked' | 'agent' | 'approved' | 'stale' | 'changes';
  tone: 'attn' | 'pending' | 'pass' | 'fail';
  icon: string;
  title: string;
}

/** The chip's review mark: your review asked for (unless snoozed), Codealong's agent still
 *  reviewing it, approved, approved only before its latest commits, or changes asked for. None
 *  while it only awaits review, for a draft, whose icon says so, or once it's merged or closed. A
 *  worktree's PR (`Pr`) has only its state and its approvals to go by; the board's (`PrItem`)
 *  says what's asked of you. */
export function reviewMark(pr: Pick<PrItem, 'state'> & Partial<Pick<PrItem, 'reviewRequested' | 'requestedBy' | 'snoozedUntil' | 'autoReview' | 'headOid' | 'lastReview' | 'mine' | 'staleApproval' | 'turn' | 'teamAsks'>>): ReviewMark | null {
  if (!isOpen(pr.state)) return null;
  const asks = questions(pr);
  if (asks.length && !pr.snoozedUntil) return { key: 'asked', tone: 'attn', icon: 'help', title: questionWords(asks) };
  if (pr.state === 'draft') return null;
  if (heldForAgent(pr)) {
    const before = approvedBefore(pr);
    return { key: 'agent', tone: 'pending', icon: 'hourglass', title: before ? `${rereviewWords(before)}: it waits on your sign-off once the agent approves them` : 'Codealong’s agent is reviewing it: it waits on your review once that’s done' };
  }
  if (pr.reviewRequested && !pr.snoozedUntil) {
    // Back with you because its author wrote after you did, or someone assigned you to it, though
    // GitHub asks nobody.
    if (pr.turn?.kind === 'authorReplied') return { key: 'asked', tone: 'attn', icon: 'eye', title: `${pr.turn.who} wrote after your last review or comment: your move` };
    if (pr.turn?.kind === 'assigned') return { key: 'asked', tone: 'attn', icon: 'eye', title: `${pr.turn.who} assigned you after your last review: your move` };
    const by = pr.requestedBy ? `, by ${pr.requestedBy}` : '';
    const yours = yourReviewNote(pr);
    const again = yours ? ' again' : '';
    const asked = agentApproves(pr) ? `Your sign-off is asked for${again}${by}: Codealong’s agent approves ${pr.autoReview?.approves?.slice(0, 7)}` : `Your review is asked for${again}${by}`;
    return { key: 'asked', tone: 'attn', icon: 'eye', title: yours ? `${asked}. ${yours}` : asked };
  }
  const stale = staleWords(pr);
  if (stale) return { key: 'stale', tone: 'attn', icon: 'history', title: stale };
  if (pr.state === 'approved') return { key: 'approved', tone: 'pass', icon: 'user-check', title: 'Approved' };
  if (pr.state === 'changes') return { key: 'changes', tone: 'fail', icon: 'file-diff', title: 'A reviewer asked for changes' };
  return null;
}

/** Whose reviews an open PR still waits on, as its card says it: you first when it's asked of you,
 *  snoozed or not, then the others as GitHub lists them. Null when it waits on nobody's, or is
 *  done. */
export function reviewersWords(pr: Pick<PrItem, 'state'> & Partial<Pick<PrItem, 'reviewRequested' | 'reviewersAsked'>>): string | null {
  if (!isOpen(pr.state)) return null;
  const names = [...(pr.reviewRequested ? ['you'] : []), ...(pr.reviewersAsked ?? [])];
  if (names.length === 0) return null;
  return `Waiting on a review from ${listed(names)}`;
}

function checksPill(c: Checks): PrPill | null {
  if (c.failed > 0) {
    const names = c.failing.length > 0 ? `: ${c.failing.join(', ')}` : '';
    return { key: 'checks', tone: 'alert', icon: 'x', text: `${c.failed} failing`, short: `${c.failed}`, title: `${plural(c.failed, 'check')} failing${names}` };
  }
  if (c.pending > 0) {
    const passed = c.passed > 0 ? `, ${c.passed} passed` : '';
    return { key: 'checks', tone: 'plain', icon: 'circle-dashed', text: `${c.pending} running`, short: `${c.pending}`, title: `${plural(c.pending, 'check')} running${passed}` };
  }
  if (c.passed > 0) return { key: 'checks', tone: 'pass', icon: 'check', text: `${c.passed}`, short: null, title: `${plural(c.passed, 'check')} passed` };
  return null;
}

/** A merged PR's one pill: Merged, or in a repo that records its deploys on GitHub, how far it
 *  has gone toward production (deploys.rs): Deploying, Deployed or Deploy failed, the
 *  deployment's own words in its title. */
function mergedPill(deploy: PrDeploy | undefined): PrPill {
  const merged = (tone: PrTone, icon: string | null, text: string, title: string): PrPill => ({ key: 'state', tone, icon, text, short: null, title });
  if (!deploy) return merged('merged', null, 'Merged', 'Merged');
  const to = deploy.environment;
  const said = deploy.says ? ` (“${deploy.says}”)` : '';
  switch (deploy.state) {
    case 'waiting':
      return merged('merged', null, 'Merged', `Merged, and not deployed to ${to} yet`);
    case 'deploying':
      return merged('merged', 'circle-dashed', 'Deploying', `Merged, and deploying to ${to}${said}`);
    case 'failed':
      return merged('alert', 'x', 'Deploy failed', `Merged, but the deploy to ${to} failed${said}`);
    case 'deployed':
      return merged('merged', 'check', 'Deployed', `Merged, and deployed to ${to}${deploy.at ? ` ${absolute(deploy.at)}` : ''}`);
  }
}

/** The pills for a PR, in a fixed order so they line up down a list: review, checks, merge, with
 *  a stale approval after the pill it qualifies. */
export function prPills(pr: PrFacts): PrPill[] {
  if (pr.state === 'merged') return [mergedPill(pr.deploy)];
  if (pr.state === 'closed') return [{ key: 'state', tone: 'quiet', icon: null, text: 'Closed', short: null, title: 'Closed without merging' }];
  const c = pr.checks;
  if (prReady(pr)) {
    const why = [pr.state === 'approved' ? 'Approved' : null, c.passed > 0 ? `${plural(c.passed, 'check')} passed` : null, 'no conflicts'].filter(Boolean).join(', ');
    const ready: PrPill = { key: 'ready', tone: 'ready', icon: 'merge', text: 'Ready to merge', short: null, title: `${why[0].toUpperCase()}${why.slice(1)}: GitHub can merge it` };
    // A teammate's agent's question goes beside it, else what it asks you itself, else where the agent stands, else whose move
    // it is, else, asked for your review again, Re-review: a review it waits on isn't to be taken
    // for one done.
    const first = questionPill(pr) ?? askedPill(pr) ?? agentPill(pr) ?? draftingPill(pr) ?? turnPill(pr) ?? reReviewPill(pr);
    return [first, ready].filter((p): p is PrPill => p !== null);
  }
  const base = pr.base ?? 'its base';
  const pills = [reviewPill(pr), stalePill(pr), checksPill(c)].filter((p): p is PrPill => p !== null);
  if (pr.merge === 'conflicts') {
    pills.push({ key: 'merge', tone: 'attn', icon: 'alert', text: 'Conflicts', short: '', title: `Conflicts with ${base}: resolve them before it can merge` });
  } else if (pr.merge === 'behind') {
    pills.push({ key: 'merge', tone: 'attn', icon: 'refresh', text: 'Out of date', short: '', title: `Behind ${base}, and the repo wants it up to date before it merges` });
  }
  return pills;
}

/** What a PR's chip says after its number where it says it in words (primitives.tsx PrChip):
 *  the first of the pills its header shows, Ready to merge, Review requested, Approved and the
 *  rest. A worktree's PR, which doesn't say whose review it waits on, reads Open rather than
 *  Awaiting review. */
export function chipWord(pr: PrFacts): string {
  const first = prPills(pr)[0];
  if (first.key === 'review' && pr.state === 'open' && pr.reviewRequested === undefined && !heldForAgent(pr)) return 'Open';
  return first.text;
}

/** What a PR's chip is colored by (chips.css `.ca-pr--*`): its state, staying purple once merged
 *  and going red only when a deploy fails, as its pill does (`mergedPill`). */
export function chipShade(pr: Pick<PrFacts, 'state' | 'deploy'>): string {
  if (pr.state === 'merged' && pr.deploy?.state === 'failed') return 'deploy-failed';
  return pr.state;
}

/** Where a PR stands at a glance, for a row that has room for its icon and, only while something
 *  holds it up, a few words (`says`); `rank` puts the one that needs something first. */
export interface PrStand {
  rank: number;
  icon: string;
  tone: 'alert' | 'attn' | 'pass' | 'plain' | 'merged';
  says: string | null;
}

type StandFacts = Pick<PrFacts, 'state' | 'checks' | 'merge' | 'deploy' | 'turn' | 'staleApproval'>;

export function prStand(pr: StandFacts): PrStand {
  if (pr.state === 'merged') return pr.deploy?.state === 'failed' ? { rank: 0, icon: 'merge', tone: 'alert', says: 'Deploy failed' } : { rank: 8, icon: 'merge', tone: 'merged', says: null };
  if (pr.state === 'closed') return { rank: 9, icon: 'pr-closed', tone: 'plain', says: null };
  const icon = pr.state === 'draft' ? 'pr-draft' : 'pr';
  const { failed } = pr.checks;
  if (failed > 0) return { rank: 1, icon: 'pr-failing', tone: 'alert', says: failed === 1 ? '1 check fails' : `${failed} checks fail` };
  if (pr.merge === 'conflicts') return { rank: 2, icon, tone: 'attn', says: 'Conflicts' };
  // Changes asked for and made, with their reviewer asked to look again, are the reviewer's move
  // (`prFlag`).
  if (pr.state === 'changes' && pr.turn?.kind !== 'rereviewAsked') return { rank: 3, icon, tone: 'attn', says: 'Changes requested' };
  if (pr.merge === 'behind') return { rank: 4, icon, tone: 'attn', says: 'Out of date' };
  // An approval of an earlier commit isn't one of what would merge (`staleWords`).
  if (pr.state === 'approved' && !staleWords(pr)) return { rank: 5, icon: 'pr-approved', tone: 'pass', says: null };
  return { rank: pr.state === 'draft' ? 7 : 6, icon, tone: 'plain', says: null };
}

/** PRs with the one that needs something first, then approved, open and drafts, then merged and
 *  closed, each kind the latest first. */
export function worstFirst<P extends StandFacts & { updatedAt: number }>(prs: readonly P[]): P[] {
  return [...prs].sort((a, b) => prStand(a).rank - prStand(b).rank || b.updatedAt - a.updatedAt);
}

/** Why a PR is your move, if it is: your review is asked for, or it's yours and GitHub would
 *  merge it, or its checks fail, or it's held up by something you can fix. It puts it under Review
 *  requested, Ready to merge or Needs work, sorted by status (PrsView.tsx `prSections`). */
export function prFlag(pr: PrItem): 'ready' | 'attn' | 'alert' | null {
  if (!isOpen(pr.state)) return null;
  // A review you snoozed waits until its time, and one the agent is on until it's done.
  if (asksYou(pr) && !pr.snoozedUntil && !heldForAgent(pr)) return 'attn';
  if (!pr.mine) return null;
  // A merge you snoozed waits until its time, as a review does.
  if (prReady(pr)) return pr.snoozedUntil ? null : 'ready';
  if (pr.checks.failed > 0) return 'alert';
  // Changes asked for are yours to make, unless their reviewer is asked to look again since,
  // which GitHub's request for changes doesn't say (`turnPill`).
  const changes = pr.state === 'changes' && pr.turn?.kind !== 'rereviewAsked';
  if (changes || pr.merge === 'conflicts' || pr.merge === 'behind') return 'attn';
  return null;
}

/** Whether you can approve it: any open PR but your own, which GitHub doesn't let you approve,
 *  whether or not your review was asked for. Request changes goes by the same. */
export function mayApprove(pr: Pick<PrItem, 'state' | 'mine'>): boolean {
  return isOpen(pr.state) && !pr.mine;
}

/* ---- Nudges ---- */

/** When a nudge sends its message, and what it tells of, as `[pull_requests] nudge_about` says
 *  (nudges.rs `keep`). */
const NUDGED_WHEN: Record<NudgeAbout, { when: string; of: string }> = {
  everything: { when: 'when someone else reviews it, asks for changes or comments, when it’s approved, merged or closed, and when its checks fail or its branch conflicts with its base', of: 'reviews, comments, an approval, a merge, failing checks and conflicts' },
  feedback: { when: 'when someone else asks for changes or comments, never for an approval or a merge', of: 'comments and requests for changes, never an approval or a merge' },
  'feedback-and-checks': { when: 'when someone else asks for changes or comments and when its checks fail or its branch conflicts with its base, never for an approval or a merge', of: 'comments, requests for changes, failing checks and conflicts, never an approval or a merge' },
  'feedback-and-merges': { when: 'when someone else asks for changes or comments and when it’s merged, never for an approval', of: 'comments, requests for changes and a merge, never an approval' },
  'feedback-checks-and-merges': { when: 'when someone else asks for changes or comments, when its checks fail or its branch conflicts with its base, and when it’s merged, never for an approval', of: 'comments, requests for changes, failing checks, conflicts and a merge, never an approval' },
};

/** What a nudge tells of, merges aside: what Settings' select picks, beside its merges box. */
export function nudgeKind(about: NudgeAbout): NudgeAbout {
  return about === 'feedback-and-merges' ? 'feedback' : about === 'feedback-checks-and-merges' ? 'feedback-and-checks' : about;
}

/** Whether a nudge tells of a merge (config.rs `NudgeAbout::merges`). */
export function nudgeMerges(about: NudgeAbout): boolean {
  return about === 'everything' || about === 'feedback-and-merges' || about === 'feedback-checks-and-merges';
}

/** `kind` (`nudgeKind`) with a merge told or not; everything tells of one either way. */
export function withMerges(kind: NudgeAbout, merges: boolean): NudgeAbout {
  const base = nudgeKind(kind);
  if (base === 'everything' || !merges) return base;
  return base === 'feedback' ? 'feedback-and-merges' : 'feedback-checks-and-merges';
}

/** What a session that isn't running is resumed to be told (nudges.rs `for_stopped`): what asks
 *  for work, never an approval or a merge. */
function forStopped(about: NudgeAbout): NudgeAbout {
  return about === 'everything' ? 'feedback-and-checks' : nudgeKind(about);
}

/** What a PR's card says under its nudge switch (nudges.rs): whether it's on and why, and who's
 *  told of what (`about`, `[pull_requests] nudge_about`). `primary` is its primary session's
 *  title, whether it runs on this Mac and what becomes of the news while it doesn't
 *  (`Board.prStopped`), when the card has it; only that session is ever told. One you marked done
 *  this week (`done`, board/prs.rs `done_primaries`) is in the archive, which the card doesn't
 *  read, so it isn't named: it's taken out of it to be told. A watched PR (`PrItem.watched`)
 *  tells of everything, a primary session that stopped too. */
export function nudgeWords(pr: Pick<PrItem, 'state' | 'nudgeByDefault'>, on: boolean, primary: { title: string; runs: boolean; stopped?: PrStopped; blocked?: boolean; done?: boolean } | null, about: NudgeAbout = 'everything', watched = false): string {
  const said = NUDGED_WHEN[watched ? 'everything' : about] ?? NUDGED_WHEN.everything;
  if (primary?.blocked) {
    const lead = on ? (pr.nudgeByDefault ? 'On for every PR of yours, by Settings.' : 'On for this PR.') : 'Off for this PR.';
    return `${lead} “${primary.title}”, its primary session, was flagged by its provider. PR notifications are blocked in Settings › Automation.`;
  }
  if (on) {
    const lead = pr.nudgeByDefault ? 'On for every PR of yours, by Settings.' : 'On for this PR.';
    if (!primary) return `${lead} No session of it is known here, so nobody is told.`;
    const named = primary.done ? 'Its primary session, which you marked done this week,' : `“${primary.title}”, its primary session,`;
    if (!primary.runs && primary.stopped === 'resumes') {
      const work = NUDGED_WHEN[watched ? 'everything' : forStopped(about)] ?? NUDGED_WHEN['feedback-and-checks'];
      return primary.done ? `${lead} ${named} is taken out of the archive and resumed out of sight to be told ${work.when}.` : `${lead} ${named} isn’t running here, so it’s resumed out of sight to be told ${work.when}.`;
    }
    if (!primary.runs && primary.stopped === 'beside') return `${lead} ${named} isn’t running here, and another of the PR’s sessions is, so it isn’t resumed beside that one: nobody is told until it runs.`;
    if (!primary.runs) return `${lead} ${named} isn’t running here, so nobody is told until it is.`;
    return `${lead} ${named} is sent a message from Codealong ${said.when}.`;
  }
  const who = primary && !primary.done ? `“${primary.title}”` : 'its primary session';
  return pr.state === 'approved' && about === 'everything'
    ? `Off for this PR. It’s approved already: turning this on tells ${who} that now, then of what happens on it next.`
    : `Off for this PR. Turned on, ${who} is told of ${said.of}.`;
}

/** A PR's primary session, the one a nudge tells, as its Primary tag says it: its key, why it's
 *  the one, how often it pushed to the PR's branch, and the machine it's on when that's another of
 *  yours, whose nudges tell it (boardLists.ts `prRowOf`). */
export interface PrPrimary {
  key: string;
  by?: PrimaryBy;
  pushes: number;
  /** Another of your machines, by name: the PR's primary session there. */
  machine?: string;
}

/** This machine's primary session of a PR (board.rs `pr_primary`), if it has one. */
export function primaryHere(pr: Pick<PrItem, 'primary' | 'primaryBy' | 'sessions'>): PrPrimary | null {
  const key = pr.primary;
  return key ? { key, by: pr.primaryBy, pushes: pr.sessions.find((s) => s.key === key)?.pushes ?? 0 } : null;
}

/** What a PR's Primary tag says: what being its primary session means, why this one is (`by`),
 *  and where to pick another. Another machine's is that machine's to nudge and to pick. */
export function primaryWords({ by, pushes, machine }: Pick<PrPrimary, 'by' | 'pushes' | 'machine'>): string {
  const why = by && {
    picked: 'It was picked as the primary one.',
    // Another machine doesn't say how often.
    pushed: pushes ? `It pushed to the PR’s branch most, ${count(pushes, 'time')}.` : 'It pushed to the PR’s branch most.',
    opened: 'It opened the PR, and no other session pushed to it more.',
    started: 'No session’s records show it opened the PR or pushed to it, so it’s the one that started first.',
    helper: 'It started the helper that made the PR, which is done, so it took the PR over.',
    other: null,
  }[by];
  const lead = machine ? `The PR’s primary session on ${machine}: when that machine nudges the PR, only this one is told what happens on it.` : 'The PR’s primary session: when the PR is nudged, only this one is told what happens on it.';
  return `${lead} ${why ? `${why} ` : ''}The PR’s menu${machine ? ' there' : ''} picks another (Primary session).`;
}

/* ---- Review comments ---- */

/** A comment "asks for a change" at this probability or more. */
export const ASKS_AT = 0.6;

/** The comments worth asking Jev about: others' comments on threads that are still open. */
export function commentsToAsk(comments: PrComment[]): PrComment[] {
  return comments.filter((c) => !c.mine && !c.resolved);
}

/** How an agent's review Codealong posted or submitted ends (autoreview.rs `signed`): the line
 *  naming the agent and how it went, then the hidden mark naming the PR and the commit it was of
 *  (`marker`). The line is the one written since 2026-10-26 or the one before, which the reviews
 *  already on GitHub keep. A follow-up's discussion mark repeats that same PR and commit,
 *  then names the author reply it considered. */
const SIGNED = /\n\n<sub>(?:Reviewed \w+ with [^\n]* · (posted|submitted) via Codealong|An agent's review \([^\n]*\) of \w+, (posted|submitted) by Codealong\.)<\/sub>\n<!-- codealong-review (\S+) ([0-9a-f]{7,40}) -->(?:\n<!-- codealong-review \3 \4 --> <!-- author-reply (\d+) -->)?\s*$/;

/** An agent's review as Codealong wrote it, with nothing of its person's in it: one posted as a
 *  comment of its own, or a review submitted with one line of text (the link to a posted one;
 *  words from the PR's box go before it as a paragraph of their own). Whether it was posted, and
 *  the commit it was of; none for anything else, a draft among them, which its person submits
 *  when they like and may have written in. */
function agentsReview(c: PrComment): { posted: boolean; commit: string; reply: string | null } | null {
  const m = c.path ? null : SIGNED.exec(c.body);
  const how = m?.[1] ?? m?.[2];
  if (!m || (how === 'submitted' && c.body.slice(0, m.index).trim().includes('\n'))) return null;
  return { posted: how === 'posted', commit: m[4], reply: m[5] ?? null };
}

/**
 * The comments that ask for a change, by what Jev said, and still stand. An agent's review
 * Codealong posted or submitted for someone stands until their agent's review of another commit
 * or newer author discussion is posted: a follow-up starts with which earlier findings are fixed
 * (autoreview.rs `again_prompt`), so the latest is the agent's whole word. A clean pass is often
 * only a comment, the approval being its person's to give, and the earlier passes' requests kept
 * counting as open after it found them fixed (a PR seen on 2026-10-22). Everything else stands
 * until it's resolved: what someone wrote later can't be told for a new pass.
 */
export function asksFor(comments: PrComment[], asks: Record<string, number>): Set<string> {
  const latest = new Map<string, { at: number; commit: string }>();
  const replies = new Map<string, Map<string, { at: number; reply: string }>>();
  for (const c of comments) {
    const review = agentsReview(c);
    if (!review?.posted || c.at == null) continue;
    if (c.at >= (latest.get(c.author)?.at ?? 0)) latest.set(c.author, { at: c.at, commit: review.commit });
    if (review.reply) {
      const byCommit = replies.get(c.author) ?? new Map();
      if (c.at >= (byCommit.get(review.commit)?.at ?? 0)) byCommit.set(review.commit, { at: c.at, reply: review.reply });
      replies.set(c.author, byCommit);
    }
  }
  const stands = (c: PrComment) => {
    const review = agentsReview(c);
    const last = latest.get(c.author);
    if (!review || !last || c.at == null || c.at >= last.at) return true;
    // An independent opinion keeps its own findings, but cannot undo a reply round that
    // already superseded the earlier findings at this commit.
    const reply = replies.get(c.author)?.get(review.commit);
    return review.commit === last.commit && (!reply || c.at >= reply.at || review.reply === reply.reply);
  };
  return new Set(commentsToAsk(comments).filter((c) => (asks[c.id] ?? 0) >= ASKS_AT && stands(c)).map((c) => c.id));
}

/** The HTML tags people and bots write into GitHub comments, which GitHub draws and the Markdown
 *  view mostly doesn't: whether it closes, and which it is. Named, so that `Vec<String>` in a
 *  comment keeps its type. */
const HTML_TAG = /<(\/?)(a|b|br|details|div|em|h[1-6]|hr|i|img|li|ol|p|picture|source|span|strong|summary|sup|table|tbody|td|th|thead|tr|ul)\b[^>]*>/gi;

/** What a comment's text is read as, whichever starts first, code as the Markdown view reads it
 *  (ui/Markdown.tsx): a fenced block, from a line starting with a fence, indented or not, to the
 *  next such line or the text's end; a hidden HTML comment; a code span, which doesn't run past a
 *  blank line; and each of `<sub>` and `</sub>` on its own, so that one inside code or a comment
 *  ends nothing. A fence written inside code doesn't end it, and a backtick inside a hidden
 *  comment doesn't open code. `m`: `^` and `$` are a line's start and end. */
const PARTS = /^[ \t]*```[^\n]*(?:\n[\s\S]*?^[ \t]*```[^\n]*$|[\s\S]*)|<!--[\s\S]*?-->|`(?:[^`\n]|\n(?![ \t]*\n))+`|<sub>\s*|\s*<\/sub>/gim;

/** A GitHub comment's text as the Markdown view shows it (ui/Markdown.tsx): its hidden HTML
 *  comments dropped (Codealong's marks on the reviews it posts are some), the line naming the agent
 *  it was reviewed with, which GitHub shows small (`<sub>`), in italics, and the HTML tags it draws left out
 *  but for those the view reads (markdownHtml.ts: a `<br>`, and a list in a table's row),
 *  everywhere but in its code, which keeps every character. */
export function commentText(body: string): string {
  const code: string[] = [];
  let out = '';
  let from = 0;
  const inRow = (at: number) => /^\s*\|/.test(body.slice(body.lastIndexOf('\n', at) + 1, at));
  const prose = (start: number, end?: number) =>
    body.slice(start, end).replace(HTML_TAG, (_, closes: string, tag: string, at: number) => {
      const name = tag.toLowerCase();
      if (name === 'br') return '<br>';
      return /^(?:ul|ol|li)$/.test(name) && inRow(start + at) ? `<${closes}${name}>` : '';
    });
  for (const m of body.matchAll(PARTS)) {
    out += prose(from, m.index);
    const part = m[0];
    // Code is set aside as it is, its place held by a mark no comment has, so that running
    // blank lines together below never touches it.
    if (part.startsWith('<!--')) out += '';
    else if (/^\s*<\/?sub>\s*$/i.test(part)) out += '*';
    else out += `\u0000${code.push(part) - 1}\u0000`;
    from = m.index + part.length;
  }
  out += prose(from);
  return out
    .replace(/\n{3,}/g, '\n\n')
    .trim()
    .replace(/\u0000(\d+)\u0000/g, (_, i: string) => code[Number(i)]);
}

/** A comment's text for a list: Markdown's marks dropped, on one line, cut short. */
export function commentPreview(body: string, max = 280): string {
  const text = commentText(body)
    .replace(/```[\s\S]*?```/g, ' [code] ')
    .replace(READ_TAG, (m) => (m.startsWith('`') ? m : ' '))
    .replace(/!\[[^\]]*\]\([^)]*\)/g, ' [image] ')
    .replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
    .replace(/[*_`>#]+/g, '')
    .replace(/\s+/g, ' ')
    .trim();
  return text.length > max ? `${text.slice(0, max - 1)}…` : text;
}
