// The head of a PR, wherever a window shows one with the box that reviews it: its card in the notch
// and the waiting window (PrCard.tsx) and its panel in the main window (PrInspector.tsx). It's the
// one a session has (SessionPanel.tsx `QueueStrip`, PanelHead.tsx), with what's commonly done to
// the PR in place of the session's: Snooze, Review with and GitHub, each a button that says its key,
// the ones its menu runs (menus.ts `PrActions`); Approve and Comment are its box's, the one place
// for them (asked 2026-12-22). Its keys run them all while it shows (`PR_CHORDS`): ⌘⏎ approves and
// ⌥⌘⏎ comments, with what's written on Review as the review's text, ⌃⌘1 to ⌃⌘7 snooze the review,
// ⌃⌘R starts a review on Review with's first choice and ⌃⌘G opens it on GitHub. One that doesn't
// apply to the PR stays in its place, dimmed, and its key does nothing.
//
// A card's window is worked from the keyboard, so there its keys work from anywhere, and what
// takes the PR off it goes on to what waits next. The main window's panel stays where it
// is, and its list keeps ⌘⏎ for opening the row selected (mainKeys.ts): there ⌘⏎ and ⌥⌘⏎ give a
// verdict from the box (PrBox.tsx `ownKeys`), and the rest are the PR's from anywhere in the
// window while its panel shows it (`panel`), ahead of the keys of the row selected in the list,
// which may be the session the PR was shown from.

import { useEffect } from 'react';
import { openUrl } from '../api';
import { useLatest } from '../latest';
import * as menus from '../menus';
import { asksYou } from '../prStatus';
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

/** What's commonly done to a PR shown with its box, by name: what its head, its keys and its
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

interface PrStripProps {
  pr: PrItem;
  actions: menus.PrActions;
  queue?: Queue;
  notice?: Notice | null;
  hotkeys: Hotkeys;
  /** What names it (PrInspector.tsx `prHead`). */
  head: PanelHeadOf;
  /** Over its panel in the main window: the list beside it has ⌘⏎ for itself, so ⌘⏎ and ⌥⌘⏎ give a
   *  verdict from the box alone (PrBox.tsx `ownKeys`), whose buttons are the ones for it, and the
   *  rest go ahead of the list's. */
  panel?: boolean;
  /** What the PR asks you waits over its box, and has ⌘⏎ until it's answered (PrAsked.tsx). */
  asksFirst?: boolean;
  /** The PR shown is on its way out: the window asked for another, which hasn't come yet. Its
   *  keys do nothing until then. */
  outgoing?: boolean;
  /** Shown in place of the session (or panel) it was shown from: the way back, at the head's
   *  start. */
  back?: PanelBackTo;
}

export function PrStrip({ pr, actions, queue, notice, hotkeys, head, panel = false, asksFirst = false, outgoing = false, back }: PrStripProps) {
  const latest = useLatest(actions);
  const leaving = useLatest(outgoing);
  const asking = useLatest(asksFirst);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // Under a dialog (the merge box's), its keys are the dialog's: ⌘⏎ there isn't Approve.
      if (e.defaultPrevented || e.isComposing || dialogUp()) return;
      const name = menus.prChordOf(e);
      if (!name || (panel && (name === 'approve' || name === 'comment')) || (name === 'approve' && asking.current)) return;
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
  }, [latest, leaving, asking, panel]);

  const { snooze, autoSnooze: prAuto, review, github } = actions;
  const autoSnoozeAction = autoSnoozeIn(snooze);
  const first = review?.items[0];
  const buttons: StripAction[] = [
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
