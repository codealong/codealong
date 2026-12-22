import { describe, expect, it } from 'vitest';
import { prEndWord, runsIn, scheduleWakes, scheduleWhen, todoDue, todoSays } from './rowEnds';
import type { PrItem, ScheduleItem, Todo } from './types';

const NOW = new Date(2026, 11, 22, 9, 0).getTime();
const pr = (over: Partial<PrItem>) => ({ state: 'open', merge: 'clean', checks: { passed: 1, failed: 0, pending: 0, skipped: 0, failing: [] }, author: 'ana', mine: false, reviewersAsked: [], ...over }) as unknown as PrItem;
const failing = { passed: 1, failed: 1, pending: 0, skipped: 0, failing: [] } as PrItem['checks'];

describe('a PR’s words', () => {
  it('say what holds up one of yours, and whose move it is', () => {
    expect(prEndWord(pr({ mine: true, checks: failing }))).toEqual({ text: '1 check fails', tone: 'alert' });
    expect(prEndWord(pr({ mine: true, reviewersAsked: ['ken'] }))?.text).toBe('Waits on ken');
    expect(prEndWord(pr({ mine: true, state: 'draft' }))).toBeNull();
  });
  it('leave Ready to merge to its heading', () => {
    const ready = pr({ mine: true, state: 'approved' });
    expect([prEndWord(ready, 'ready'), prEndWord(ready, 'fixing')?.text]).toEqual([null, 'Ready to merge']);
  });
  it('say whose move changes asked for are, after what fails', () => {
    const turn = (kind: string, over: Partial<PrItem> = {}) => prEndWord(pr({ mine: true, state: 'changes', turn: { kind, who: 'ken' } as PrItem['turn'], ...over }));
    expect(['replyNeeded', 'reviewerReplied', 'rereviewAsked'].map((k) => turn(k))).toEqual([
      { text: 'Reply needed', tone: 'attn' },
      { text: 'Reviewer replied', tone: 'attn' },
      { text: 'Re-review asked', tone: 'plain' },
    ]);
    expect(turn('replyNeeded', { checks: failing })?.text).toBe('1 check fails');
    expect(turn('rereviewAsked', { merge: 'conflicts' })?.text).toBe('Conflicts');
  });
  it('say first that a teammate’s agent asked you something', () => {
    const teamAsks = [{ from: 'Alex', text: 'Which scope?' }] as PrItem['teamAsks'];
    expect([prEndWord(pr({ teamAsks, reviewRequested: true }), 'requested'), prEndWord(pr({ teamAsks, mine: true, checks: failing }))]).toEqual([
      { text: 'ana · question', tone: 'attn' },
      { text: 'Question', tone: 'attn' },
    ]);
  });
  it('say an approval is of an earlier commit', () => {
    expect(prEndWord(pr({ mine: true, state: 'approved', staleApproval: { commit: '1234567890', by: ['ken'] } as PrItem['staleApproval'] }))?.text).toBe('Stale approval');
  });
  it('say it waits on your review where no heading does', () => {
    const asked = pr({ reviewRequested: true });
    const held = pr({ reviewRequested: true, autoReview: { holds: true } as PrItem['autoReview'] });
    expect([prEndWord(asked, 'requested'), prEndWord(asked, 'all'), prEndWord(asked)].map((w) => w?.text)).toEqual(['ana', 'ana · your review', 'ana · your review']);
    expect([prEndWord(held, 'agent'), prEndWord(held)].map((w) => w?.text)).toEqual(['ana', 'ana · agent reviewing']);
  });
  it('lead with the author of someone else’s, with no color for what isn’t yours to fix', () => {
    expect(prEndWord(pr({ checks: failing }))).toEqual({ text: 'ana · 1 check fails' });
    expect(prEndWord(pr({ state: 'draft' }))).toEqual({ text: 'ana' });
  });
});

describe('a todo’s words', () => {
  const todo = (over: Partial<Todo>) => ({ status: 'todo', title: 'x', ...over }) as Todo;
  it('say what it waits on, and nothing once it’s done', () => {
    expect(todoSays(todo({ waiting: { note: 'the vendor', since: 1 } }), [])).toBe('Waits for the vendor');
    expect(todoSays(todo({}), [{ title: 'Ship it' }])).toBe('Waits on “Ship it”');
    expect(todoSays(todo({ status: 'done', waiting: { note: 'the vendor', since: 1 } }), [])).toBe('');
  });
  it('give its due date a few letters', () => {
    const due = (d: string) => todoDue(todo({ due: d }), NOW);
    expect(['2026-12-18', '2026-12-22', '2026-12-23', '2026-12-25'].map((d) => due(d)?.text)).toEqual(['4 days late', 'Today', 'Tomorrow', 'Fri']);
    expect(due('2026-12-18')?.tone).toBe('overdue');
    // A year only where the month alone would mislead.
    expect([due('2027-01-15')?.text, due('2027-12-15')?.text]).toEqual(['Jan 15', 'Dec 15, 2027']);
  });
});

describe('a schedule’s words', () => {
  const at = (over: object) => ({ when: { kind: 'time', rule: 'daily 9:00' }, whenWords: 'Every day at 9:00', run: { to: 'new', folder: '', account: '' }, ...over }) as unknown as ScheduleItem;
  it('leave a watch’s command and that one runs once to its panel and icon', () => {
    expect(scheduleWhen(at({ when: { kind: 'watch', every: '15m', command: 'gh run list' }, whenWords: 'When `gh run list` prints new lines' }), NOW)).toBe('Watches every 15m');
    const once = { when: { kind: 'time', rule: 'once 2026-12-28 8:00' }, whenWords: 'Once, 2026-12-28 at 8:00' };
    expect(scheduleWhen(at(once), NOW)).toBe('Dec 28 at 8:00');
    expect(scheduleWhen(at({ when: { kind: 'time', rule: 'once 2027-01-05 9:00' }, whenWords: 'Once, 2027-01-05 at 9:00' }), NOW)).toBe('Jan 5, 2027 at 9:00');
  });
  it('name the bot it wakes, and nothing for a new session', () => {
    expect(scheduleWakes(at({ run: { to: 'bot', bot: 'b' } }), () => null, () => 'Triage')).toBe('Triage');
    expect(scheduleWakes(at({}), () => null)).toBeNull();
  });
  it('count its next run in one unit, days by the calendar', () => {
    const inMin = (m: number) => runsIn({ nextAt: NOW + m * 60_000 }, NOW);
    expect([inMin(12), inMin(130), inMin(24 * 60 + 5), inMin(14 * 24 * 60)]).toEqual(['in 12m', 'in 2h', 'in 1d', 'in 14d']);
    expect([runsIn({ nextAt: NOW + 1e6, when: { kind: 'watch' } }, NOW), runsIn({ nextAt: NOW + 1e6, paused: true }, NOW)]).toEqual(['', '']);
  });
});
