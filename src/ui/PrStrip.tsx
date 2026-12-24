// The strip over a PR's header, wherever a window shows one PR with the box that reviews it: its
// card in the notch and the waiting window (PrCard.tsx), and in the main window the head of its
// panel (PrInspector.tsx, PanelHead.tsx). It's the one a session's card and panel have
// (SessionPanel.tsx `QueueStrip`), with what's commonly done to the PR in place of the session's:
// Approve and Comment, with what's written on Review as the review's text, which a panel leaves to
// its box, the one place for them there (asked 2026-12-22); Snooze, Review with and GitHub,
// each a button that says its key, the ones its menu runs (menus.ts `PrActions`). Its keys run
// them while it shows (`PR_CHORDS`): ⌘⏎ approves, ⌥⌘⏎ comments, ⌃⌘1 to ⌃⌘7 snooze the review,
// ⌃⌘R starts a review on Review with's first choice and ⌃⌘G opens it on GitHub. One that doesn't
// apply to the PR stays in its place, dimmed, and its key does nothing.
//
// A card's window is worked from the keyboard, so there its keys work from anywhere, and what
// takes the PR off it goes on to what waits next (`after`). The main window's panel stays where it
// is, and its list keeps ⌘⏎ for opening the row selected (mainKeys.ts): there ⌘⏎ and ⌥⌘⏎ give a
// verdict from the box (PrBox.tsx `ownKeys`), and the rest are the PR's from anywhere in the
// window while its panel shows it (`head`), ahead of the keys of the row selected in the list,
// which may be the session the PR was shown from.

import { useEffect } from 'react';
import { openUrl } from '../api';
import { useLatest } from '../latest';
import * as menus from '../menus';
import { agentsWords } from '../agentReview';
import { verdictWords } from '../prDraft';
import { askerOf, asksYou } from '../prStatus';
import { errorText, type Report } from '../report';
import { reviewItems } from '../review';
import { AUTO_SNOOZE_CHORD, autoPrSnooze, autoSnoozeIn, reviewSnoozeMenu } from '../snooze';
import type { Lane, PrItem, ReviewsCfg, Usage, Verdict } from '../types';
import { dialogUp } from './focusTrap';
import type { PrBox } from './PrBox';
import type { PanelBackTo } from './primitives';
import type { StripAction } from './Hotkey';
import type { PanelHeadOf } from './PanelHead';
import { QueueStrip, snoozeKeys, type Hotkeys, type Notice, type Queue } from './SessionPanel';

/** What a PR's actions need of the window that shows it. */
export interface PrActionsHost {
  report: Report;
  /** The board's worktrees and plan usage, for where a review starts and on which account. */
  lanes: Lane[];
  usage: Usage[];
  /** The board's `[reviews]` for the PR's repo, for whom Review with… starts on by default. */
  reviews?: ReviewsCfg | null;
  now: number;
  /** It left what waits on you, and how: a card's window goes on, or back to the session it was
   *  shown from. None where the window stays on it (the panel). */
  leave?: (done: menus.Left) => void;
}

/** How a card's window says the PR left with each verdict. */
export const LEFT: Record<Verdict, menus.Left> = { approve: 'approved', comment: 'commented on', 'request-changes': 'changes requested' };

/** What's commonly done to a PR shown with its box, by name: what its strip, its keys and its
 *  menu run. A verdict goes with what's written on Review. */
export function prActions(pr: PrItem, box: PrBox, { report, lanes, usage, reviews, now, leave }: PrActionsHost): menus.PrActions {
  const { reviewable, review } = box;
  const reviewWith = reviewItems(box.unlisted ? { ...pr, key: undefined } : pr, lanes, box.accounts, usage, report, () => leave?.('review started'), now, reviews, box.groups);
  return {
    approve: reviewable ? { label: `Approve #${pr.number}`, run: () => review('approve') } : undefined,
    // A comment still goes to a PR that's closed, as from the box.
    comment: { label: 'Comment', run: () => review('comment') },
    changes: reviewable ? { label: 'Request changes', run: () => review('request-changes') } : undefined,
    review: reviewWith.length > 0 ? { label: 'Review with', items: reviewWith } : undefined,
    // As a session's snooze settles (menus.ts `settle`): the review has left what waits on you
    // at once, and what goes wrong is reported after.
    snooze: reviewSnoozeMenu(
      pr,
      now,
      (act) => {
        leave?.('snoozed');
        act.catch((e: unknown) => report.error(errorText(e)));
      },
      true,
    ),
    autoSnooze: (asksYou(pr) || pr.waitsToMerge) && pr.state !== 'merged' && pr.state !== 'closed' ? autoPrSnooze(pr, now) : undefined,
    github: { label: 'Open on GitHub', run: () => void openUrl(pr.url).catch((e: unknown) => report.error(errorText(e))) },
  };
}

/** What a verdict submits past what's written on Review alone, as the box's buttons say it: a bot's
 *  draft of a reply, the agent's review (your draft review, or a link to the review posted), or your
 *  draft review on GitHub with its comments. Null for only what's written. */
function sends(pr: PrItem, box: PrBox, verdict: 'approve' | 'comment'): string | null {
  if (verdict === 'comment' && box.reply) return `Post ${box.reply.draft?.name}’s draft reply to ${askerOf(box.reply)}, as your comment`;
  if (box.agents === verdict) {
    const yours = box.reviewText.trim() ? ', what you wrote before it' : '';
    return `${verdict === 'approve' ? 'Approve' : 'Comment'} ${agentsWords(pr.autoReview?.stage ?? '', box.draft ? box.draft.count : null)}${yours}`;
  }
  return box.draft ? `${verdictWords(verdict, box.draft) ?? ''}, what’s written on Review going first` : null;
}

interface PrStripProps {
  pr: PrItem;
  actions: menus.PrActions;
  /** The box the verdicts go from: what they'd submit with what's written, and whether one is on
   *  its way. */
  box: PrBox;
  /** Where the window goes once a verdict takes the PR off it: on to what waits next, or back to
   *  the session it was shown from. None where it stays (the panel). */
  after?: 'on' | 'back';
  queue?: Queue;
  notice?: Notice | null;
  hotkeys: Hotkeys;
  /** The PR's panel in the main window, whose head it is (PanelHead.tsx): what names it there. The
   *  list beside it has ⌘⏎ for itself, so ⌘⏎ and ⌥⌘⏎ give a verdict from the box alone (PrBox.tsx
   *  `ownKeys`), whose buttons are the ones for it, and the rest go ahead of the list's. */
  head?: PanelHeadOf;
  /** The PR shown is on its way out: the window asked for another, which hasn't come yet. Its
   *  keys do nothing until then. */
  outgoing?: boolean;
  /** Shown in place of the session (or panel) it was shown from: the way back, at the strip's
   *  start. */
  back?: PanelBackTo;
}

export function PrStrip({ pr, actions, box, after, queue, notice, hotkeys, head, outgoing = false, back }: PrStripProps) {
  const panel = !!head;
  const latest = useLatest(actions);
  const leaving = useLatest(outgoing);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // Under a dialog (the merge box's), its keys are the dialog's: ⌘⏎ there isn't Approve.
      if (e.defaultPrevented || e.isComposing || dialogUp()) return;
      const name = menus.prChordOf(e);
      if (!name || (panel && (name === 'approve' || name === 'comment'))) return;
      // Taken whether it applies or not, so that what's behind the PR (the row selected in the
      // main window's list) doesn't take it instead.
      e.preventDefault();
      const action = menus.prChorded(latest.current, e);
      if (action && !leaving.current) action.run();
    };
    // The main window's keys may have been listening since before the panel showed the PR (it's
    // shown from a session's chip, the session still selected), so in the panel these go first, as
    // the event comes down. A card's window has nothing else for them, and listens as the event
    // comes back up, after what in the card has ⌘⏎ for itself (a draft comment's editor's).
    window.addEventListener('keydown', onKey, panel);
    return () => window.removeEventListener('keydown', onKey, panel);
  }, [latest, leaving, panel]);

  const sign = (name: keyof typeof menus.PR_CHORDS) => menus.chordSigns(menus.PR_CHORDS[name] ?? '');
  const notReviewable = pr.mine ? 'GitHub doesn’t let you approve your own PR' : 'It’s closed';
  const then = after ? `, and go ${after}` : '';
  // Where the verdicts' keys are the box's, the buttons say so.
  const fromBox = (name: 'approve' | 'comment') => (panel ? ` (${sign(name)} from the box)` : '');
  const says = (verdict: 'approve' | 'comment', alone: string) => sends(pr, box, verdict) ?? alone;
  const { approve, comment, snooze, autoSnooze: prAuto, review, github } = actions;
  const autoSnoozeAction = autoSnoozeIn(snooze);
  const first = review?.items[0];
  const sending = box.sending ? 'Sending a review to GitHub' : null;
  const buttons: StripAction[] = [
    { label: 'Approve', inHead: 'menu', chord: menus.PR_CHORDS.approve, title: sending ?? (approve ? `${says('approve', 'Approve it, with what’s written on Review as the review’s text')}${then}${fromBox('approve')}` : notReviewable), run: approve && !sending ? () => approve.run() : undefined },
    { label: 'Comment', inHead: 'menu', chord: menus.PR_CHORDS.comment, title: sending ?? `${box.stillOpen ? '' : 'It’s closed, and a comment still goes to it. '}${says('comment', 'Comment on it with what’s written on Review')}${then}${fromBox('comment')}`, run: comment && !sending ? () => comment.run() : undefined },
    {
      label: 'Snooze',
      headIcon: 'moon',
      hint: prAuto?.short,
      chord: AUTO_SNOOZE_CHORD,
      title:
        autoSnoozeAction && prAuto
          ? `Auto snooze: ${prAuto.label[0].toLowerCase()}${prAuto.label.slice(1)} (${prAuto.why}). ${menus.chordSigns(AUTO_SNOOZE_CHORD)}`
          : snooze
            ? `Snooze ${pr.reviewRequested ? 'the review' : 'it'}: it waits apart until its time comes. ${snoozeKeys(snooze)}`
            : pr.reviewRequested
              ? 'The review can’t be snoozed'
              : 'Neither your review nor your merge waits on it: there’s nothing to snooze',
      menuTitle: snooze ? `More snooze times. ${snoozeKeys(snooze)}` : undefined,
      run: autoSnoozeAction ? () => autoSnoozeAction.run() : undefined,
      menu: snooze?.items,
    },
    { label: 'Review with', headIcon: 'user-check', chord: menus.PR_CHORDS.review, title: review ? `Start Codealong’s review of it on an account${first && first !== 'separator' && !('items' in first) ? `; the key starts it: ${first.label}` : ''}` : 'No account can start a review here', menu: review?.items },
    { label: 'GitHub', headIcon: 'brand-github', chord: menus.PR_CHORDS.github, title: 'Open it on GitHub', run: () => github.run() },
  ];
  return <QueueStrip queue={queue} notice={notice} hotkeys={hotkeys} buttons={buttons} of="this PR" back={back} head={head} />;
}
