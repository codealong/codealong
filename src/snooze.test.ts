import { describe, expect, it, vi } from 'vitest';
import { snoozeAhead } from './ahead';
import { askWords, AUTO_SNOOZE_CHORD, autoPrSnooze, autoSnooze, autoSnoozeIn, limitSnoozeTitle, reviewSnoozeMenu, snoozeChoices, snoozeChorded, snoozedWords, snoozeMenu, suggestedIn, suggestedSnooze, suggestedWhy, untilWords } from './snooze';
import type { MenuAction, MenuGroup } from './contextMenu';

// What a menu's time asks for, without an engine to ask.
vi.mock('./ahead', async (original) => ({ ...(await original<typeof import('./ahead')>()), snoozeAhead: vi.fn(() => Promise.resolve()) }));

// Local times, so the tests read the same in any time zone.
const at = (day: number, hour: number, minute = 0) => new Date(2026, 8, day, hour, minute).getTime();
const oct = (day: number, hour: number, minute = 0) => new Date(2026, 9, day, hour, minute).getTime();
const NOW = at(28, 14, 10); // Monday 2:10 PM

const labels = (menu: MenuGroup | undefined) => (menu?.items ?? []).map((i) => (i === 'separator' ? '-' : i.label));
const named = (choices: ReturnType<typeof snoozeChoices>, label: RegExp) => choices.find((c) => label.test(c.label));

describe('snooze', () => {
  it('offers a few times from now, 5 PM, the next morning and the next week, each with its chord', () => {
    expect(snoozeChoices(NOW)).toEqual([
      { label: 'For 15 minutes', until: at(28, 14, 25), chord: 'Ctrl+Cmd+1' },
      { label: 'For 30 minutes', until: at(28, 14, 40), chord: 'Ctrl+Cmd+2' },
      { label: 'For 1 hour', until: at(28, 15, 10), chord: 'Ctrl+Cmd+3' },
      { label: 'For 3 hours', until: at(28, 17, 10), chord: 'Ctrl+Cmd+4' },
      { label: 'Until 5 PM', until: at(28, 17), chord: 'Ctrl+Cmd+5' },
      { label: 'Until tomorrow 9 AM', until: at(29, 9), chord: 'Ctrl+Cmd+6' },
      { label: 'Until Oct 5, 9 AM', until: oct(5, 9), chord: 'Ctrl+Cmd+7' },
    ]);
  });

  it('offers 5 PM from the morning until it is less than an hour off, and keeps the others’ chords', () => {
    const evening = (now: number) => named(snoozeChoices(now), /^Until 5 PM$/);
    expect(evening(at(28, 5))).toEqual({ label: 'Until 5 PM', until: at(28, 17), chord: 'Ctrl+Cmd+5' });
    expect(evening(at(28, 16))?.until).toBe(at(28, 17));
    expect(evening(at(28, 16, 1))).toBeUndefined();
    expect(evening(at(28, 20))).toBeUndefined();
    // In the small hours it would come after the next morning, which is that same day's.
    expect(evening(at(29, 1, 30))).toBeUndefined();
    const late = snoozeChoices(at(28, 16, 30));
    expect(late.map((c) => c.chord)).toEqual(['Ctrl+Cmd+1', 'Ctrl+Cmd+2', 'Ctrl+Cmd+3', 'Ctrl+Cmd+4', 'Ctrl+Cmd+6', 'Ctrl+Cmd+7']);
  });

  it('takes the small hours as still the night before', () => {
    expect(named(snoozeChoices(at(29, 1, 30)), /9 AM$/)).toEqual({ label: 'Until 9 AM', until: at(29, 9), chord: 'Ctrl+Cmd+6' });
    expect(named(snoozeChoices(at(29, 5)), /9 AM$/)).toEqual({ label: 'Until tomorrow 9 AM', until: at(30, 9), chord: 'Ctrl+Cmd+6' });
  });

  it('snoozes for the next week until the Monday after the next morning', () => {
    const week = (now: number) => snoozeChoices(now).find((c) => c.chord === 'Ctrl+Cmd+7');
    // Friday afternoon: past the weekend.
    expect(week(oct(2, 16))).toEqual({ label: 'Until Mon 9 AM', until: oct(5, 9), chord: 'Ctrl+Cmd+7' });
    // Sunday evening, when the next morning is Monday's: the Monday after that.
    expect(week(oct(4, 20))?.until).toBe(oct(12, 9));
    // The small hours of a Monday, whose own morning is the next.
    expect(week(oct(5, 2))?.until).toBe(oct(12, 9));
    expect(week(oct(5, 10))).toEqual({ label: 'Until Oct 12, 9 AM', until: oct(12, 9), chord: 'Ctrl+Cmd+7' });
  });

  it('says when a snooze ends as a clock does', () => {
    expect(untilWords(at(28, 15, 40), NOW)).toBe('3:40 PM');
    expect(untilWords(at(29, 9), NOW)).toBe('tomorrow 9 AM');
    expect(untilWords(oct(2, 9, 5), at(30, 8))).toBe('Fri 9:05 AM');
    expect(untilWords(oct(10, 21), NOW)).toBe('Oct 10, 9 PM');
  });

  it('offers Pick a time…, and Wake now for a session that is snoozed already, and says until when', () => {
    const onDone = () => {};
    const fresh = snoozeMenu(['k'], NOW, { onDone });
    expect(fresh.label).toBe('Snooze');
    expect(labels(fresh)).toEqual(['For 15 minutes', 'For 30 minutes', 'For 1 hour', 'For 3 hours', 'Until 5 PM', 'Until tomorrow 9 AM', 'Until Oct 5, 9 AM', 'Pick a time…']);
    const snoozed = snoozeMenu(['k'], NOW, { until: at(28, 15, 40), onDone });
    expect(snoozed.label).toBe('Snoozed until 3:40 PM');
    expect(labels(snoozed).slice(-3)).toEqual(['Pick a time…', '-', 'Wake now']);
    expect(snoozeMenu(['a', 'b'], NOW, { label: 'Snooze these', onDone }).label).toBe('Snooze these');
  });

  it('finds a time by its chord, which shows only where the window takes chords', () => {
    const onDone = () => {};
    const plain = snoozeMenu(['k'], at(28, 16, 30), { onDone });
    expect(plain.items.some((i) => i !== 'separator' && 'accelerator' in i && i.accelerator)).toBe(false);
    expect(snoozeChorded(plain, '6')?.label).toBe('Until tomorrow 9 AM');
    // 5 PM's chord picks nothing once it's no longer offered, rather than the next time down.
    expect(snoozeChorded(plain, '5')).toBeNull();
    expect(snoozeChorded(plain, '8')).toBeNull();
    const chorded = snoozeMenu(['k'], NOW, { onDone, chords: true });
    expect((chorded.items[4] as MenuAction).accelerator).toBe('Ctrl+Cmd+5');
    expect(snoozeChorded(chorded, '5')).toBe(chorded.items[4]);
  });

  it('offers a snooze until the time a session’s last reply says its work goes on', () => {
    const thursday = oct(1, 9);
    const read = { archived: false, insight: { waitsUntil: thursday } };
    expect(suggestedSnooze(read, NOW)).toEqual({ until: thursday, why: 'reply', reader: undefined, by: 'Read from its reply' });
    // An agent's tag says who, and why where it said.
    const tagged = { archived: false, insight: { waitsUntil: thursday, by: 'claude:claude:boss', byTitle: 'Orchestrator', note: 'The release is Thursday' } };
    expect(suggestedSnooze(tagged, NOW)).toMatchObject({ reader: 'Orchestrator', by: 'Tagged by Orchestrator: The release is Thursday' });
    // An agent that read it is named with the time; a decision model, whichever it is, isn't.
    expect(suggestedWhy(suggestedSnooze(read, NOW)!)).toBe('as its reply says');
    expect(suggestedWhy(suggestedSnooze(tagged, NOW)!)).toBe('as Orchestrator read its reply');
    expect(suggestedSnooze({ archived: false, insight: { ...tagged.insight, byTitle: undefined } }, NOW)?.reader).toBe('an agent');
    // A decision model's day under a tag that read something else is the model's, without the agent's note.
    expect(suggestedSnooze({ archived: false, insight: { ...tagged.insight, waitsByJev: true } }, NOW)).toMatchObject({ reader: undefined, by: 'Read from its reply' });
    // Not for a reply that names no time, a time all but here or gone by, nor a session that's
    // snoozed already or archived.
    expect(suggestedSnooze({ archived: false, insight: { landing: 'pushed' } }, NOW)).toBeNull();
    expect(suggestedSnooze({ archived: false }, NOW)).toBeNull();
    expect(suggestedSnooze({ archived: false, insight: { waitsUntil: at(28, 14, 12) } }, NOW)).toBeNull();
    expect(suggestedSnooze({ archived: false, insight: { waitsUntil: at(28, 9) } }, NOW)).toBeNull();
    expect(suggestedSnooze({ ...read, snoozedUntil: at(28, 15) }, NOW)).toBeNull();
    expect(suggestedSnooze({ ...read, archived: true }, NOW)).toBeNull();
    // Nor a bot's session, whose reply names the day something it watches is due.
    expect(suggestedSnooze({ ...read, bot: { id: 'b-1', slug: 'security', name: 'Security', n: 3, current: true } }, NOW)).toBeNull();
  });

  it('offers a snooze until the usage limit that stopped a session lifts, ahead of its reply’s time', () => {
    const lifts = at(28, 22);
    const limit = { meter: 'week', resetsAt: lifts, at: at(28, 13), moveTo: 'claude2', continues: true };
    const stopped = { archived: false, status: 'error' as const, limit };
    expect(suggestedSnooze(stopped, NOW)).toEqual({ until: lifts, why: 'limit' });
    // The limit is what holds it up, whatever its last reply said of later.
    expect(suggestedSnooze({ ...stopped, insight: { waitsUntil: oct(1, 9) } }, NOW)?.why).toBe('limit');
    // Not once it's working again, nor for a limit that lifts in a moment or has lifted: its
    // reply's time stands then, where it has one.
    const thursday = { waitsUntil: oct(1, 9) };
    expect(suggestedSnooze({ ...stopped, status: 'working' }, NOW)).toBeNull();
    expect(suggestedSnooze({ ...stopped, status: 'working', insight: thursday }, NOW)?.why).toBe('reply');
    expect(suggestedSnooze({ ...stopped, limit: { ...limit, resetsAt: at(28, 14, 12) } }, NOW)).toBeNull();
    expect(suggestedSnooze({ ...stopped, limit: { ...limit, resetsAt: at(28, 14) }, insight: thursday }, NOW)?.why).toBe('reply');
    // Nor for a session that's snoozed already or archived.
    expect(suggestedSnooze({ ...stopped, snoozedUntil: at(28, 15) }, NOW)).toBeNull();
    expect(suggestedSnooze({ ...stopped, archived: true }, NOW)).toBeNull();
    // Its menu's first line says why then.
    const menu = snoozeMenu(['k'], NOW, { onDone: () => {}, suggested: suggestedSnooze(stopped, NOW), chords: true });
    expect(labels(menu)[0]).toBe('Until 10 PM, when its limit lifts');
    expect(snoozeChorded(menu, '8')?.label).toBe('Until 10 PM, when its limit lifts');
  });

  it('offers a snooze until its account has room where credits ran out or the limit says no time', () => {
    const lifts = at(29, 18);
    const limit = { meter: 'week', resetsAt: lifts, spendCapped: true, at: at(28, 13), moveTo: null };
    const stopped = { archived: false, status: 'error' as const, limit };
    // Out of credits: buying more frees it before the limit lifts, which is the latest.
    expect(suggestedSnooze(stopped, NOW)).toEqual({ until: lifts, why: 'room' });
    // No time said: a month after the refusal at the latest, and nothing once that's all but here.
    const unsaid = { ...stopped, limit: { ...limit, resetsAt: null, spendCapped: false, meter: null } };
    expect(suggestedSnooze(unsaid, NOW)).toEqual({ until: at(28, 13) + 31 * 24 * 3_600_000, why: 'room' });
    expect(suggestedSnooze({ ...unsaid, limit: { ...unsaid.limit, at: NOW - 31 * 24 * 3_600_000 + 60_000 } }, NOW)).toBeNull();
    expect(suggestedSnooze({ ...stopped, status: 'working' }, NOW)).toBeNull();

    // Its menu's first line says no time, and snoozes until room with the latest time.
    const menu = snoozeMenu(['k'], NOW, { onDone: () => {}, suggested: suggestedSnooze(stopped, NOW), chords: true });
    expect(labels(menu)[0]).toBe('Until it has room');
    expect(snoozeChorded(menu, '8')?.label).toBe('Until it has room');
    snoozeChorded(menu, '8')?.run();
    expect(snoozeAhead).toHaveBeenLastCalledWith(['k'], lifts, false, true, 'room');
    // A time of the menu's own is a plain snooze.
    snoozeChorded(menu, '1')?.run();
    expect(snoozeAhead).toHaveBeenLastCalledWith(['k'], at(28, 14, 25), false, false, undefined);
    // Snoozed so, it says so in place of its time.
    expect(labels(snoozeMenu(['k'], NOW, { onDone: () => {}, until: lifts, forRoom: true }))).toContain('Wake now');
    expect(snoozeMenu(['k'], NOW, { onDone: () => {}, until: lifts, forRoom: true }).label).toBe('Snoozed until it has room');
    expect(snoozedWords({ snoozedUntil: lifts, snoozedForRoom: true }, NOW)).toBe('it has room');
    expect(snoozedWords({ snoozedUntil: lifts }, NOW)).toBe('tomorrow 6 PM');

    // The banner's button says what frees it, and the latest it lasts.
    expect(limitSnoozeTitle({ until: lifts, why: 'room' }, limit, NOW)).toBe('It leaves what waits on you until its account has room again: once credits are bought, its spend limit is raised or a reset is used, and when the limit lifts, tomorrow 6 PM, at the latest');
    expect(limitSnoozeTitle({ until: oct(28, 13), why: 'room' }, unsaid.limit, NOW)).toBe('It leaves what waits on you until its account has room again: once another turn on it goes through or its usage reads room, and Oct 28, 1 PM at the latest');
    expect(limitSnoozeTitle({ until: at(28, 22), why: 'limit' }, { ...limit, spendCapped: false }, NOW)).toBe('It leaves what waits on you until 10 PM, when the limit lifts');
  });

  it('puts the suggested time first in the menu, with a chord of its own', () => {
    const onDone = () => {};
    const menu = snoozeMenu(['k'], NOW, { onDone, suggested: { until: oct(1, 9), why: 'reply', reader: 'Orchestrator' }, chords: true });
    expect(labels(menu).slice(0, 3)).toEqual(['Until Thu 9 AM, as Orchestrator read its reply', '-', 'For 15 minutes']);
    expect(labels(menu)).toHaveLength(10);
    const first = menu.items[0] as MenuAction;
    expect(first.accelerator).toBe(AUTO_SNOOZE_CHORD);
    expect(snoozeChorded(menu, '8')).toBe(first);
    expect(suggestedIn(menu)).toBe(first);
    expect(autoSnoozeIn(menu)).toBe(first);
    // The times keep their own chords.
    expect(snoozeChorded(menu, '1')?.label).toBe('For 15 minutes');
    // None suggested: its chord picks nothing, and there's nothing to offer by itself.
    const plain = snoozeMenu(['k'], NOW, { onDone });
    expect(snoozeChorded(plain, '8')).toBeNull();
    expect(suggestedIn(plain)).toBeNull();
    expect(suggestedIn(undefined)).toBeNull();
  });

  it('names a review’s snooze as the review’s, with Auto snooze first and the same times', () => {
    const onDone = () => {};
    const pr = { key: 'o/r#12', number: 12, reviewRequested: true, state: 'open' as const, snoozedUntil: null };
    const fresh = reviewSnoozeMenu(pr, NOW, onDone, true);
    expect(fresh?.label).toBe('Snooze review');
    expect(labels(fresh).slice(0, 2)).toEqual(['Auto · For 1 hour', '-']);
    expect((fresh?.items[0] as MenuAction).accelerator).toBe(AUTO_SNOOZE_CHORD);
    expect(labels(fresh)).toHaveLength(10);
    const snoozed = reviewSnoozeMenu({ ...pr, snoozedUntil: at(29, 9) }, NOW, onDone);
    expect(snoozed?.label).toBe('Review snoozed until tomorrow 9 AM');
    expect(labels(snoozed).slice(-1)).toEqual(['Wake now']);
    // Event-driven PR snooze words.
    expect(reviewSnoozeMenu({ ...pr, snoozedUntil: at(28, 14, 40), snoozedWake: 'checks-done' }, NOW, onDone)?.label).toBe('Review snoozed until CI finishes');
    // Only a review that waits on you snoozes.
    expect(reviewSnoozeMenu({ ...pr, reviewRequested: false }, NOW, onDone)).toBeUndefined();
    expect(reviewSnoozeMenu({ ...pr, state: 'merged' }, NOW, onDone)).toBeUndefined();
  });

  it('snoozes a working bot’s questions past the end of its turn, even on a second snooze', () => {
    const bot = { id: 'b-watch', slug: 'watch', name: 'Watch', n: 1, current: true, askedAt: NOW - 60_000 };
    const s = { status: 'working' as const, bot, archived: false, lastActivity: NOW };
    for (const active of [s, { ...s, background: 'Building', snoozedUntil: NOW + 60_000 }]) {
      const choice = autoSnooze(active, null, NOW);
      expect([choice.until, choice.wake]).toEqual([NOW + 3_600_000, undefined]);
    }
  });

  it('autoSnooze picks across all three tiers and attaches event wakeups', () => {
    const base = { status: 'unread' as const, archived: false, lastActivity: NOW - 5 * 60_000 };
    const openPr = { number: 42, state: 'open' as const, checks: { passed: 3, failed: 0, pending: 0, skipped: 0, failing: [] } };
    // Tier 1: pending CI checks -> CI event wakeup.
    const ci = autoSnooze(base, { ...openPr, checks: { ...openPr.checks, pending: 2 } }, NOW);
    expect(ci).toMatchObject({ tier: 1, wake: 'checks-done', short: 'CI', label: 'Until CI finishes' });
    // Tier 1: working turn -> turn-done wakeup.
    const working = autoSnooze({ ...base, status: 'working' }, null, NOW);
    expect(working).toMatchObject({ tier: 1, wake: 'turn-done', short: 'done', label: 'Until turn ends' });
    // Tier 2: decision model snoozeFor, with staleness guard on short waits.
    const model15 = autoSnooze({ ...base, insight: { snoozeFor: '15m', snoozeForP: 0.8 } }, null, NOW);
    expect(model15).toMatchObject({ tier: 2, short: '15m', until: at(28, 14, 25) });
    const stale15 = autoSnooze({ ...base, lastActivity: NOW - 3 * 3_600_000, insight: { snoozeFor: '15m', snoozeForP: 0.8 } }, null, NOW);
    expect(stale15).toMatchObject({ tier: 3, short: '3h' });
    // Tier 2: 3h on an open PR attaches pr-activity wakeup.
    const model3hPr = autoSnooze({ ...base, insight: { snoozeFor: '3h', snoozeForP: 0.75 } }, openPr, NOW);
    expect(model3hPr).toMatchObject({ tier: 2, wake: 'pr-activity', short: '3h' });
    // Late evening snaps 3h to next morning.
    const late = at(28, 19, 0);
    const snapped = autoSnooze({ ...base, lastActivity: late - 60_000, insight: { snoozeFor: '3h', snoozeForP: 0.9 } }, null, late);
    expect(snapped).toMatchObject({ tier: 2, short: 'tmrw', until: at(29, 9) });
    // Tier 3 fallback for Needs attention.
    expect(autoSnooze({ ...base, status: 'needs' }, null, NOW)).toMatchObject({ tier: 3, short: '1h' });
    // snoozedWords formats all wakeup events cleanly.
    expect(snoozedWords({ snoozedUntil: at(28, 14, 40), snoozedWake: 'checks-done' }, NOW)).toBe('CI finishes');
    expect(snoozedWords({ snoozedUntil: at(28, 14, 40), snoozedWake: 'turn-done' }, NOW)).toBe('turn ends');
    expect(snoozedWords({ snoozedUntil: at(28, 17, 10), snoozedWake: 'pr-activity' }, NOW)).toBe('5:10 PM or PR activity');
  });

  it('autoPrSnooze picks CI, failing checks, large review, and ready-to-merge horizons', () => {
    const base = { number: 7, state: 'open' as const, reviewRequested: true, checks: { passed: 2, failed: 0, pending: 0, skipped: 0, failing: [] }, additions: 20, deletions: 10, changedFiles: 2 };
    expect(autoPrSnooze({ ...base, checks: { ...base.checks, pending: 1 } }, NOW)).toMatchObject({ wake: 'checks-done', short: 'CI' });
    expect(autoPrSnooze({ ...base, checks: { ...base.checks, failed: 1 } }, NOW)).toMatchObject({ wake: 'pr-activity', short: '3h' });
    expect(autoPrSnooze(base, NOW)).toMatchObject({ wake: 'pr-activity', short: '1h' });
    expect(autoPrSnooze({ ...base, additions: 600 }, NOW)).toMatchObject({ wake: 'pr-activity', short: '3h' });
    const merge = autoPrSnooze({ ...base, reviewRequested: false, waitsToMerge: true }, NOW);
    expect(merge.short).toBe('1h');
    expect(merge.wake).toBeUndefined();
  });

  it('names what Pick a time… snoozes', () => {
    const titles: Record<string, string> = { a: 'Fix the flaky test' };
    const titleOf = (key: string) => titles[key];
    expect(askWords({ keys: ['a'], reviews: false }, titleOf)).toBe('“Fix the flaky test”');
    expect(askWords({ keys: ['gone'], reviews: false }, titleOf)).toBe('1 session');
    expect(askWords({ keys: ['a', 'b'], reviews: false }, titleOf)).toBe('2 sessions');
    expect(askWords({ keys: ['northwind/app#12'], reviews: true }, titleOf)).toBe('your review of #12');
    expect(askWords({ keys: ['northwind/app#12', 'northwind/app#13'], reviews: true }, titleOf)).toBe('2 reviews');
  });
});
