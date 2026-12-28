// Snoozing a session: it stays off the floating bar's Needs you and Your turn until the time you
// pick, then comes back, as Your turn if nothing else would bring it (board::apply_snooze). A
// review asked of you snoozes the same way: the PR stays out of Review requested, the bar's
// reviews and the mark until its time (board::apply_review_snoozes). The engine keeps snoozes in
// state.json; these are the menus that set them, and Pick a time… asks the main window for any
// other time (ui/SnoozeDialog.tsx).
//
// Auto snooze (`autoSnooze`, `autoPrSnooze`, mirrored in src-tauri/crates/engine/src/autosnooze.rs) is the
// default action for Snooze on ⇧⌘H (`AUTO_SNOOZE_CHORD`), picking a duration and optional early
// wakeup event (`SnoozeWake`: room back, CI finished, PR activity, turn ended) in three tiers:
//   1. Hard facts (usage limit, agent-tagged waitsUntil, pending CI checks, active turn, bg job).
//   2. Decision model read (`insight.waitsUntil` specific day, or `insight.snoozeFor` bucket).
//   3. Deterministic fallback by PR state, session status, and time of day.
// Sessions whose last reply explicitly puts work off to a later day, or whose usage limit stopped
// them, also surface `suggestedSnooze` as the sparkle line above the box (`SnoozeSuggestion.tsx`)
// or the limit banner button (`SessionHeader.tsx`), wired to the same Auto snooze hotkey.

import { snoozeAhead, snoozedFrom, snoozeReviewsAhead } from './ahead';
import { showMain, todoOp } from './api';
import type { MenuAction, MenuGroup } from './contextMenu';
import { readBy, readerOf } from './insights';
import { asksYou } from './prStatus';
import type { Pr, PrItem, Session, SessionLimit, SnoozeWake, Todo } from './types';

const MIN = 60_000;
const HOUR = 60 * MIN;
/** The longest a snooze until room lasts, from the refusal, where the limit doesn't say when it
 *  lifts: as long as the engine counts a refusal as word that its account is out (start.rs
 *  `REFUSED_FOR`), which a monthly spend limit's month is inside. */
const ROOM_LONGEST = 31 * 24 * HOUR;
/** Tomorrow's snooze ends at this hour, and before this hour "tomorrow" still means this morning. */
export const MORNING = 9;
const SMALL_HOURS = 5;
/** The end of the working day, offered while it's an hour off or more. */
const EVENING = 17;
/** `3h` pressed at or after this hour snaps to next morning so it doesn't wake late at night. */
const LATE_THREE_HOUR = 18;
const MONDAY = 1;
/** A `15m`/`30m` decision read from a turn older than this is stale and falls through to Tier 3. */
const STALE_SHORT = 2 * HOUR;
/** Minimum probability for `insight.snoozeFor` to stand. */
const SNOOZE_FOR_MIN_P = 0.45;

export interface SnoozeChoice {
  label: string;
  until: number;
  /** Its chord (`SNOOZE_CHORDS` or `AUTO_SNOOZE_CHORD`). */
  chord: string;
}

/** The default Auto snooze chord: ⇧⌘H (Ctrl+Shift+H on Linux/Windows), beside ⌘E Seen and ⇧⌘E Done. */
export const AUTO_SNOOZE_CHORD = 'Shift+Cmd+H';

/** The chord for each time a snooze can run to, in the menu's order: ⌃⌘1 for the first (15
 *  minutes) to ⌃⌘7 for the last (the next week). 5 PM's, ⌃⌘5, picks nothing while it isn't
 *  offered. */
export const SNOOZE_CHORDS = ['Ctrl+Cmd+1', 'Ctrl+Cmd+2', 'Ctrl+Cmd+3', 'Ctrl+Cmd+4', 'Ctrl+Cmd+5', 'Ctrl+Cmd+6', 'Ctrl+Cmd+7'];
/** Legacy alias chord (`⌃⌘8`) for the top auto/suggested snooze item so existing muscle memory keeps working. */
export const SUGGESTED_CHORD = 'Ctrl+Cmd+8';
/** Every ⌃⌘+digit chord a Snooze menu can respond to. */
const MENU_CHORDS = [...SNOOZE_CHORDS, SUGGESTED_CHORD];

/** What Auto snooze picks for a session or PR (mirrors src-tauri/crates/engine/src/autosnooze.rs `AutoSnooze`). */
export interface AutoSnooze {
  until: number;
  wake?: SnoozeWake;
  /** Compact token for the split button: `CI`, `room`, `done`, `15m`, `30m`, `1h`, `3h`, `5 PM`, `tmrw`, `Thu`, `Mon`. */
  short: string;
  /** Full menu / strip-note phrasing: `Until CI finishes`, `For 30 minutes`, `Until Thu 9 AM`. */
  label: string;
  /** Plain-language reason for tooltips. */
  why: string;
  /** 1 = hard fact, 2 = decision read, 3 = deterministic fallback. */
  tier: 1 | 2 | 3;
}

/** A time to offer a proactive snooze banner/button until, and why then. */
export interface SuggestedSnooze {
  until: number;
  /** What comes then: its last reply says the work goes on (`reply`), the usage limit that
   *  stopped it lifts (`limit`), or its account has room again (`room`: out of credits, or a limit
   *  that doesn't say when it lifts), `until` being the latest. */
  why: 'reply' | 'limit' | 'room';
  /** Who read the reply that way, by name: the agent that tagged it (insights.ts `readerOf`),
   *  said with the time wherever it's offered (`suggestedWhy`). None for a decision model's read,
   *  which goes unnamed, and for a limit, which its harness said. */
  reader?: string;
  /** That read, for a tooltip (insights.ts `readBy`), with the agent's note. */
  by?: string;
}

/** What ends a suggested time's line wherever it's offered, by why it's suggested: who read the
 *  reply that way, as two readers can (a decision model, unnamed, or the agent that tagged it), or the limit that
 *  lifts then. A snooze until room says no time (`suggestedLabel`). */
export function suggestedWhy(s: Pick<SuggestedSnooze, 'why' | 'reader'>): string {
  return s.why !== 'reply' ? 'when its limit lifts' : s.reader ? `as ${s.reader} read its reply` : 'as its reply says';
}

/** What a snooze until room runs to, in place of its time. */
const ROOM_WORDS = 'it has room';

/** When a session's or PR's snooze ends, in words: its wakeup event where there is one, else its
 *  time (`untilWords`). Mirrors autosnooze.rs `snoozed_words`. */
export function snoozedWords(s: { snoozedUntil?: number | null; snoozedForRoom?: boolean; snoozedWake?: SnoozeWake }, now: number): string {
  const wake = s.snoozedWake ?? (s.snoozedForRoom ? 'room' : undefined);
  const until = s.snoozedUntil ?? now;
  if (wake === 'room') return ROOM_WORDS;
  if (wake === 'checks-done') return 'CI finishes';
  if (wake === 'turn-done') return 'turn ends';
  if (wake === 'pr-activity') return `${untilWords(until, now)} or PR activity`;
  return untilWords(until, now);
}

/** A suggested time less than this far off isn't worth a snooze. */
const WORTH = 5 * MIN;

/**
 * The proactive snooze offer for a session (Snooze until it lifts on the usage-limit card above the
 * reply box, SessionBlocker.tsx, or the sparkle line in SnoozeSuggestion.tsx): only fires for
 * explicit usage limits or replies/tags that put work off to a later time, so it never nags on
 * ordinary turns.
 */
export function suggestedSnooze(s: Pick<Session, 'insight' | 'snoozedUntil' | 'archived' | 'limit'> & Partial<Pick<Session, 'status' | 'bot'>>, now: number): SuggestedSnooze | null {
  if (s.snoozedUntil || s.archived) return null;
  const limit = s.status !== 'working' ? s.limit : null;
  const lifts = limit?.resetsAt;
  const latest = limit && (lifts ?? limit.at + ROOM_LONGEST);
  if (limit && latest && latest - now >= WORTH) return { until: latest, why: limit.spendCapped || lifts == null ? 'room' : 'limit' };
  // A bot's reply is a turn of its conversation, which goes on as it's woken: a day it names is
  // when something it watches is due, not when it next has something for you.
  if (s.bot) return null;
  const until = s.insight?.waitsUntil;
  if (!until || until - now < WORTH) return null;
  // Who read the day: a decision model's, under a tag that read something else, is said as the model's.
  const read = s.insight?.waitsByJev ? undefined : s.insight;
  const note = read?.by && read.note ? `: ${read.note}` : '';
  return { until, why: 'reply', reader: readerOf(read), by: `${readBy(read)}${note}` };
}

/** What the limit banner's snooze does, under the pointer (ui/SessionHeader.tsx): until the limit
 *  lifts, or until the account has room again, and what brings that. */
export function limitSnoozeTitle(s: Pick<SuggestedSnooze, 'until' | 'why'>, limit: Pick<SessionLimit, 'spendCapped' | 'resetsAt'> | null | undefined, now: number): string {
  const when = untilWords(s.until, now);
  if (s.why !== 'room') return `It leaves what waits on you until ${when}, when the limit lifts`;
  const how = limit?.spendCapped ? 'credits are bought, its spend limit is raised or a reset is used' : 'another turn on it goes through or its usage reads room';
  const latest = limit?.resetsAt != null ? `when the limit lifts, ${when},` : when;
  return `It leaves what waits on you until its account has room again: once ${how}, and ${latest} at the latest`;
}

/** The next morning at nine: this morning's in the small hours. */
export function nextMorning(now: number): Date {
  const d = new Date(now);
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() + (d.getHours() < SMALL_HOURS ? 0 : 1), MORNING);
}

function nextMonday(now: number): number {
  const day = nextMorning(now);
  return new Date(day.getFullYear(), day.getMonth(), day.getDate() + ((MONDAY - day.getDay() + 7) % 7 || 7), MORNING).getTime();
}

function thisEvening(now: number): number | null {
  const d = new Date(now);
  if (d.getHours() < SMALL_HOURS) return null;
  const evening = new Date(d.getFullYear(), d.getMonth(), d.getDate(), EVENING).getTime();
  return evening - now >= HOUR ? evening : null;
}

function morningShort(now: number): string {
  return new Date(now).getHours() < SMALL_HOURS ? '9 AM' : 'tmrw';
}

function compactUntil(at: number, now: number): string {
  const day = (t: number) => {
    const d = new Date(t);
    return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  };
  const days = Math.round((day(at) - day(now)) / (24 * HOUR));
  if (days <= 0) {
    const d = new Date(at);
    const h = d.getHours() % 12 || 12;
    const m = d.getMinutes();
    const half = d.getHours() < 12 ? 'AM' : 'PM';
    return m === 0 ? `${h} ${half}` : `${h}:${String(m).padStart(2, '0')}`;
  }
  if (days === 1) return 'tmrw';
  return new Date(at).toLocaleDateString('en-US', days < 7 ? { weekday: 'short' } : { month: 'short', day: 'numeric' });
}

function threeHoursOrMorning(now: number): { until: number; short: string; label: string } {
  if (new Date(now).getHours() >= LATE_THREE_HOUR) {
    const until = nextMorning(now).getTime();
    return { until, short: morningShort(now), label: `Until ${untilWords(until, now)}` };
  }
  return { until: now + 3 * HOUR, short: '3h', label: 'For 3 hours' };
}

function resolveBucket(bucket: string, now: number): { until: number; short: string; label: string } | null {
  if (bucket === '15m') return { until: now + 15 * MIN, short: '15m', label: 'For 15 minutes' };
  if (bucket === '30m') return { until: now + 30 * MIN, short: '30m', label: 'For 30 minutes' };
  if (bucket === '1h') return { until: now + HOUR, short: '1h', label: 'For 1 hour' };
  if (bucket === '3h') return threeHoursOrMorning(now);
  if (bucket === 'evening') {
    const ev = thisEvening(now);
    if (ev != null) return { until: ev, short: '5 PM', label: `Until ${untilWords(ev, now)}` };
    const at = nextMorning(now).getTime();
    return { until: at, short: morningShort(now), label: `Until ${untilWords(at, now)}` };
  }
  if (bucket === 'tomorrow') {
    const at = nextMorning(now).getTime();
    return { until: at, short: morningShort(now), label: `Until ${untilWords(at, now)}` };
  }
  if (bucket === 'week') {
    const at = nextMonday(now);
    return { until: at, short: 'Mon', label: `Until ${untilWords(at, now)}` };
  }
  return null;
}

const isPrOpen = (state: Pr['state']) => state !== 'merged' && state !== 'closed';

/**
 * Picks the smartest snooze duration and optional early wakeup event for a session
 * (mirrors src-tauri/crates/engine/src/autosnooze.rs `for_session`).
 */
export function autoSnooze(
  s: Pick<Session, 'status' | 'archived' | 'limit' | 'insight' | 'background' | 'agents' | 'lastActivity' | 'bot'>,
  pr: Pick<Pr, 'number' | 'state' | 'checks'> | null | undefined,
  now: number,
): AutoSnooze {
  // Tier 1A: Usage limit (while not actively working).
  if (s.status !== 'working' && s.limit) {
    const latest = s.limit.resetsAt ?? s.limit.at + ROOM_LONGEST;
    if (latest - now >= WORTH) {
      if (s.limit.spendCapped || s.limit.resetsAt == null) {
        return { until: latest, wake: 'room', short: 'room', label: 'Until it has room', why: 'until its account has room again', tier: 1 };
      }
      return { until: latest, short: compactUntil(latest, now), label: `Until ${untilWords(latest, now)}`, why: 'when its limit lifts', tier: 1 };
    }
  }

  // Tier 1B: Agent-tagged waitsUntil.
  if (s.insight?.by && !s.insight.waitsByJev && s.insight.waitsUntil && s.insight.waitsUntil - now >= WORTH) {
    const until = s.insight.waitsUntil;
    return { until, short: compactUntil(until, now), label: `Until ${untilWords(until, now)}`, why: `as ${readerOf(s.insight)} read its reply`, tier: 1 };
  }

  // Tier 1C: Pending CI checks on an open PR.
  if (pr && isPrOpen(pr.state) && pr.checks.pending > 0) {
    return { until: now + 30 * MIN, wake: 'checks-done', short: 'CI', label: 'Until CI finishes', why: `CI checks pending on PR #${pr.number} (30m max)`, tier: 1 };
  }

  // A bot's open questions outlast its turn, even when you snooze it again.
  const status = s.status === 'working' && s.bot?.current && s.bot.askedAt != null ? 'needs' : s.status;
  // Tier 1D: Actively working turn (wakes when this turn ends).
  if (status === 'working' && !(s.agents && s.agents.length > 0) && !s.background) {
    return { until: now + 30 * MIN, wake: 'turn-done', short: 'done', label: 'Until turn ends', why: 'wakes when this turn finishes (30m max)', tier: 1 };
  }

  // Tier 1E: Background job or polling command.
  if (s.background && (s.insight?.background === 'job' || s.insight?.background === 'polling')) {
    return {
      until: now + 30 * MIN,
      short: '30m',
      label: 'For 30 minutes',
      why: s.insight.background === 'job' ? 'background job running' : 'background command polling',
      tier: 1,
    };
  }

  // Tier 2A: Decision model explicit future day (waitsUntil).
  if (s.insight?.waitsUntil && s.insight.waitsUntil - now >= WORTH) {
    const until = s.insight.waitsUntil;
    return { until, short: compactUntil(until, now), label: `Until ${untilWords(until, now)}`, why: 'as its reply says', tier: 2 };
  }

  // Tier 2B: Decision model snoozeFor bucket.
  const awaitingPrReview = pr && pr.state === 'open' && pr.checks.failed === 0 ? pr : null;
  if (s.insight?.snoozeFor) {
    const bucket = s.insight.snoozeFor;
    const sure = (s.insight.snoozeForP ?? 1) >= SNOOZE_FOR_MIN_P;
    const replied = s.lastActivity;
    const staleShort = (bucket === '15m' || bucket === '30m') && !s.background && now - replied > STALE_SHORT;
    if (sure && !staleShort) {
      const resolved = resolveBucket(bucket, now);
      if (resolved) {
        const wake: SnoozeWake | undefined = awaitingPrReview && (bucket === '3h' || bucket === 'evening' || bucket === 'tomorrow') ? 'pr-activity' : undefined;
        const why = wake && awaitingPrReview ? `from session contents; wakes early on PR #${awaitingPrReview.number} activity` : 'from session contents';
        return { ...resolved, ...(wake ? { wake } : {}), why, tier: 2 };
      }
    }
  }

  // Tier 3: Deterministic fallback.
  if (awaitingPrReview) {
    return { ...threeHoursOrMorning(now), wake: 'pr-activity', why: `waiting for review on PR #${awaitingPrReview.number}; wakes early on activity`, tier: 3 };
  }
  if (status === 'needs' || status === 'error') {
    return { until: now + HOUR, short: '1h', label: 'For 1 hour', why: 'default for a session needing attention', tier: 3 };
  }
  if (status === 'working') {
    return { until: now + 30 * MIN, wake: 'turn-done', short: 'done', label: 'Until turn ends', why: 'wakes when this turn finishes (30m max)', tier: 3 };
  }
  if (s.status === 'unread') {
    const h = new Date(now).getHours();
    if (h >= EVENING || h < SMALL_HOURS) {
      const until = nextMorning(now).getTime();
      return { until, short: morningShort(now), label: `Until ${untilWords(until, now)}`, why: 'revisit next morning', tier: 3 };
    }
    return { until: now + 3 * HOUR, short: '3h', label: 'For 3 hours', why: 'revisit later today', tier: 3 };
  }
  const until = nextMorning(now).getTime();
  return { until, short: morningShort(now), label: `Until ${untilWords(until, now)}`, why: 'revisit next morning', tier: 3 };
}

/**
 * Picks the smartest snooze duration and optional early wakeup event for an open PR waiting on
 * review or merge (mirrors src-tauri/crates/engine/src/autosnooze.rs `for_pr`).
 */
export function autoPrSnooze(
  pr: Pick<PrItem, 'state' | 'reviewRequested'> & Partial<Pick<PrItem, 'teamAsks' | 'number' | 'checks' | 'waitsToMerge' | 'additions' | 'deletions' | 'changedFiles'>>,
  now: number,
): AutoSnooze {
  const num = pr.number != null ? `#${pr.number}` : 'this PR';
  const checks = pr.checks;
  if (checks && checks.pending > 0) {
    return { until: now + 30 * MIN, wake: 'checks-done', short: 'CI', label: 'Until CI finishes', why: `CI checks pending on ${num} (30m max)`, tier: 1 };
  }
  if (checks && checks.failed > 0) {
    return { ...threeHoursOrMorning(now), wake: 'pr-activity', why: `checks failing on ${num}; wakes early on new commits`, tier: 1 };
  }
  if (pr.state === 'draft') {
    const until = nextMorning(now).getTime();
    return { until, wake: 'pr-activity', short: morningShort(now), label: `Until ${untilWords(until, now)}`, why: `draft PR ${num}; wakes early on updates`, tier: 1 };
  }
  if (pr.waitsToMerge && !asksYou(pr)) {
    return { until: now + HOUR, short: '1h', label: 'For 1 hour', why: `${num} is ready to merge; check back in 1 hour`, tier: 3 };
  }
  const large = (pr.additions ?? 0) + (pr.deletions ?? 0) >= 500 || (pr.changedFiles ?? 0) >= 15;
  if (large) {
    const h = new Date(now).getHours();
    if (h >= EVENING || h < SMALL_HOURS) {
      const until = nextMorning(now).getTime();
      return { until, wake: 'pr-activity', short: morningShort(now), label: `Until ${untilWords(until, now)}`, why: `large PR ${num}; wakes early on updates`, tier: 3 };
    }
    return { until: now + 3 * HOUR, wake: 'pr-activity', short: '3h', label: 'For 3 hours', why: `large PR ${num}; wakes early on updates`, tier: 3 };
  }
  return { until: now + HOUR, wake: 'pr-activity', short: '1h', label: 'For 1 hour', why: `review requested on ${num}; wakes early on updates`, tier: 3 };
}

/** The times a snooze can run to: a few from now; 5 PM, from the morning until it's less than
 *  an hour off; the next morning; and the Monday morning after it, a week on when the next
 *  morning is a Monday's, so the two are never the same time. */
export function snoozeChoices(now: number): SnoozeChoice[] {
  const d = new Date(now);
  const day = nextMorning(now);
  const morning = day.getTime();
  const evening = new Date(d.getFullYear(), d.getMonth(), d.getDate(), EVENING).getTime();
  const week = nextMonday(now);
  // In the chords' order: one left out keeps its chord to itself.
  const times = [
    { label: 'For 15 minutes', until: now + 15 * MIN },
    { label: 'For 30 minutes', until: now + 30 * MIN },
    { label: 'For 1 hour', until: now + HOUR },
    { label: 'For 3 hours', until: now + 3 * HOUR },
    d.getHours() >= SMALL_HOURS && evening - now >= HOUR ? { label: `Until ${untilWords(evening, now)}`, until: evening } : null,
    { label: `Until ${untilWords(morning, now)}`, until: morning },
    { label: `Until ${untilWords(week, now)}`, until: week },
  ];
  return times.flatMap((t, i) => (t ? [{ ...t, chord: SNOOZE_CHORDS[i] }] : []));
}

function clock(at: number): string {
  return new Date(at).toLocaleTimeString('en-US', { hour: 'numeric', minute: '2-digit' }).replace(':00', '').replace(/\s/g, ' ');
}

/** When a snooze ends, as a clock says it: `3:40 PM` today, `tomorrow 9 AM`, `Fri 9 AM` within the
 *  week, `Oct 3, 9 AM` beyond. */
export function untilWords(at: number, now: number): string {
  const day = (t: number) => {
    const d = new Date(t);
    return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  };
  const days = Math.round((day(at) - day(now)) / (24 * HOUR));
  if (days <= 0) return clock(at);
  if (days === 1) return `tomorrow ${clock(at)}`;
  const date = new Date(at).toLocaleDateString('en-US', days < 7 ? { weekday: 'short' } : { month: 'short', day: 'numeric' });
  return `${date}${days < 7 ? '' : ','} ${clock(at)}`;
}

/** Which of a Snooze menu's ⌃⌘+digit chords ⌃⌘ with this key is, from 0, the legacy suggested
 *  chord (`⌃⌘8`) after the times' own; -1 for a key that's none of them. */
export function snoozeChordIndex(key: string): number {
  return MENU_CHORDS.indexOf(`Ctrl+Cmd+${key}`);
}

/** A time in a snooze menu, with the chord that picks it whether or not the menu shows it. */
interface TimeAction extends MenuAction {
  chord: string;
  /** True on the top Auto snooze choice (`autoSnoozeIn`). */
  auto?: boolean;
}

/** The time ⌃⌘ with this key picks in a snooze menu (`timesMenu`), or none: a key that isn't a
 *  snooze chord, or the chord of a time the menu doesn't offer now. `⌃⌘8` (`SUGGESTED_CHORD`)
 *  aliases the menu's Auto snooze choice. */
export function snoozeChorded(menu: MenuGroup, key: string): MenuAction | null {
  const chord = MENU_CHORDS[snoozeChordIndex(key)];
  if (!chord) return null;
  if (chord === SUGGESTED_CHORD) {
    const auto = autoSnoozeIn(menu);
    if (auto) return auto;
  }
  const it = menu.items.find((i) => i !== 'separator' && 'chord' in i && i.chord === chord);
  return it && it !== 'separator' && !('items' in it) ? it : null;
}

/** The default Auto snooze action in a Snooze menu (first item when present), run by clicking the
 *  primary half of the Snooze split button or pressing `AUTO_SNOOZE_CHORD` (`⇧⌘H`). */
export function autoSnoozeIn(menu: MenuGroup | undefined): MenuAction | null {
  if (!menu) return null;
  const it = menu.items.find((i) => i !== 'separator' && !('items' in i) && 'auto' in i && (i as TimeAction).auto);
  return it && it !== 'separator' && !('items' in it) ? it : null;
}

/** The suggested time in a session's Snooze menu, to offer by itself (ui/SnoozeSuggestion.tsx,
 *  SessionHeader.tsx): returns the top Auto snooze action when present, else the legacy chord. */
export function suggestedIn(menu: MenuGroup | undefined): MenuAction | null {
  return autoSnoozeIn(menu) ?? (menu ? snoozeChorded(menu, SUGGESTED_CHORD.slice(-1)) : null);
}

/** What Pick a time… asks the main window to snooze (api.ts `Reveal`): sessions, or your review
 *  of PRs. */
export interface SnoozeAsk {
  keys: string[];
  reviews: boolean;
}

/** What Pick a time… snoozes, for its dialog's title: a session by its title (`titleOf`, none
 *  for one the window doesn't list), your review of a PR by its number, or how many. */
export function askWords(ask: SnoozeAsk, titleOf: (key: string) => string | undefined): string {
  const n = ask.keys.length;
  const one = n === 1 ? ask.keys[0] : undefined;
  if (ask.reviews) return one ? `your review of #${one.slice(one.lastIndexOf('#') + 1)}` : `${n} reviews`;
  const title = one && titleOf(one);
  return title ? `“${title}”` : `${n} ${n === 1 ? 'session' : 'sessions'}`;
}

interface SnoozeOpts {
  label?: string;
  /** When the snooze it has now ends, for one that's snoozed. */
  until?: number | null;
  /** The snooze it has now is until its account has room, `until` only the latest. */
  forRoom?: boolean;
  /** Event that wakes the current snooze early before `until`. */
  wake?: SnoozeWake;
  /** Gets each snooze as it goes, to say how it went the window's way. */
  onDone: (act: Promise<void>) => void;
  /** Each time says its chord, where the window takes them. */
  chords?: boolean;
  /** Auto snooze choice (`autoSnooze` / `autoPrSnooze`): offered first as the default action on ⇧⌘H. */
  auto?: AutoSnooze | null;
  /** Legacy suggested snooze when callers pass `suggested` without `auto`. */
  suggested?: Pick<SuggestedSnooze, 'until' | 'why' | 'reader'> | null;
}

/** A snooze's times as a submenu, each setting it with `set`; Pick a time…, which asks the main
 *  window for another (ui/SnoozeDialog.tsx), whichever window this is, where it can (`ask`); and
 *  Wake now for one that's snoozed already. Auto snooze comes first, apart from the rest. */
function timesMenu(set: (until: number | null, room?: boolean, wake?: SnoozeWake) => Promise<void>, ask: SnoozeAsk | null, now: number, opts: SnoozeOpts, label: string): MenuGroup {
  const done = opts.onDone;
  const time = (c: SnoozeChoice, room = false, wake?: SnoozeWake, auto = false): TimeAction => ({
    label: c.label,
    run: () => done(set(c.until, room, wake)),
    chord: c.chord,
    ...(auto ? { auto: true } : {}),
    ...(opts.chords ? { accelerator: c.chord } : {}),
  });
  const items: (TimeAction | MenuAction | 'separator')[] = snoozeChoices(now).map((c) => time(c));
  const auto = opts.auto;
  const suggested = opts.suggested;
  if (auto) {
    const detail = auto.why.startsWith('as ') || auto.why === 'when its limit lifts' ? `, ${auto.why}` : '';
    const autoLabel = `Auto · ${auto.label}${detail}`;
    items.unshift(time({ label: autoLabel, until: auto.until, chord: AUTO_SNOOZE_CHORD }, auto.wake === 'room', auto.wake, true), 'separator');
  } else if (suggested) {
    const lbl = suggested.why === 'room' ? `Until ${ROOM_WORDS}` : `Until ${untilWords(suggested.until, now)}, ${suggestedWhy(suggested)}`;
    items.unshift(time({ label: lbl, until: suggested.until, chord: AUTO_SNOOZE_CHORD }, suggested.why === 'room', suggested.why === 'room' ? 'room' : undefined, true), 'separator');
  }
  if (ask) {
    items.push({
      label: 'Pick a time…',
      run: () => {
        // The main window asks, snoozes and says how that went; this one says they left, as for a
        // time of its own, once they're snoozed (a queue goes on to the next), and nothing if the
        // dialog is put away. The main window coming forward is all there is to fail here.
        snoozedFrom(ask.keys, ask.reviews, () => done(Promise.resolve()));
        void showMain({ kind: 'snooze', ...ask }).catch(() => {});
      },
    });
  }
  if (opts.until) items.push('separator', { label: 'Wake now', run: () => done(set(null)) });
  return { label, items };
}

/** The Snooze submenu for sessions: Auto snooze first, then the times, and Wake now for one
 *  that's snoozed already. */
export function snoozeMenu(keys: string[], now: number, opts: SnoozeOpts): MenuGroup {
  const until = opts.until ? `Snoozed until ${snoozedWords({ snoozedUntil: opts.until, snoozedForRoom: opts.forRoom, snoozedWake: opts.wake }, now)}` : 'Snooze';
  return timesMenu((u, room, wake) => snoozeAhead(keys, u, false, room, wake), { keys, reviews: false }, now, opts, opts.label ?? until);
}

/** Snooze review for several PRs at once, each an open one that asks for your review or waits on
 *  you to merge it: Auto snooze (each PR by its own auto choice), the times, and Wake now where
 *  any is snoozed already. */
export function reviewsSnoozeMenu(
  prs: (Pick<PrItem, 'key' | 'snoozedUntil' | 'reviewRequested' | 'state'> & Partial<Pick<PrItem, 'number' | 'checks' | 'waitsToMerge' | 'additions' | 'deletions' | 'changedFiles'>>)[],
  now: number,
  onDone: SnoozeOpts['onDone'],
  chords = false,
): MenuGroup {
  const until = Math.max(0, ...prs.map((p) => p.snoozedUntil ?? 0)) || null;
  const keys = prs.map((p) => p.key);
  const what = prs.every((p) => p.reviewRequested) ? (prs.length === 1 ? 'review' : 'reviews') : prs.length === 1 ? 'PR' : 'PRs';
  const menu = timesMenu((u, _r, wake) => snoozeReviewsAhead(keys, u, false, wake), { keys, reviews: true }, now, { until, onDone, chords }, `Snooze ${prs.length} ${what}`);
  if (prs.length === 1) {
    const a = autoPrSnooze(prs[0], now);
    const act: TimeAction = { label: `Auto · ${a.label}`, run: () => onDone(snoozeReviewsAhead([prs[0].key], a.until, false, a.wake)), chord: AUTO_SNOOZE_CHORD, auto: true, ...(chords ? { accelerator: AUTO_SNOOZE_CHORD } : {}) };
    menu.items.unshift(act, 'separator');
  } else if (prs.length > 1) {
    const act: TimeAction = {
      label: `Auto · Snooze ${prs.length} ${what}`,
      run: () => onDone(Promise.all(prs.map((p) => { const a = autoPrSnooze(p, now); return snoozeReviewsAhead([p.key], a.until, false, a.wake); })).then(() => undefined)),
      chord: AUTO_SNOOZE_CHORD,
      auto: true,
      ...(chords ? { accelerator: AUTO_SNOOZE_CHORD } : {}),
    };
    menu.items.unshift(act, 'separator');
  }
  return menu;
}

/** The Snooze submenu for a todo in what waits on you (the notch's todo card): the times, and
 *  Wake now for one that's snoozed already. Its due date stays as it is. The main window's
 *  snooze dialog takes sessions and reviews, so there's no Pick a time… yet. */
export function todoSnoozeMenu(t: Pick<Todo, 'id' | 'snoozedUntil'>, now: number, onDone: SnoozeOpts['onDone'], chords = false): MenuGroup {
  const until = t.snoozedUntil ?? null;
  const set = (u: number | null) => todoOp({ op: 'update', id: t.id, patch: { snoozed: u } }).then(() => undefined);
  return timesMenu(set, null, now, { until, onDone, chords }, until ? `Snoozed until ${untilWords(until, now)}` : 'Snooze');
}

/** The Snooze review submenu for an open PR that asks for your review, or Snooze for one of yours
 *  that waits on you to merge it (`PrItem.waitsToMerge`): Auto snooze first, the times, and Wake
 *  now for one that's snoozed already. None for any other PR. */
export function reviewSnoozeMenu(
  pr: Pick<PrItem, 'key' | 'reviewRequested' | 'waitsToMerge' | 'state' | 'snoozedUntil'> & Partial<Pick<PrItem, 'teamAsks' | 'number' | 'snoozedWake' | 'checks' | 'additions' | 'deletions' | 'changedFiles'>>,
  now: number,
  onDone: SnoozeOpts['onDone'],
  chords = false,
): MenuGroup | undefined {
  if (!(asksYou(pr) || pr.waitsToMerge) || pr.state === 'merged' || pr.state === 'closed') return undefined;
  const until = pr.snoozedUntil;
  const words = snoozedWords(pr, now);
  const label = pr.reviewRequested ? (until ? `Review snoozed until ${words}` : 'Snooze review') : until ? `Snoozed until ${words}` : 'Snooze';
  const auto = autoPrSnooze(pr, now);
  return timesMenu((u, _r, wake) => snoozeReviewsAhead([pr.key], u, false, wake), { keys: [pr.key], reviews: true }, now, { until, wake: pr.snoozedWake, auto, onDone, chords }, label);
}
