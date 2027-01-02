import { describe, expect, it } from 'vitest';
import { ALL_PROJECTS } from './quick';
import { asksRunsOn, blankSchedule, commandStand, doesWords, fireCommand, firstSchedule, foldingSectionOf, lookFailed, newScheduleFolder, nextWords, OUTCOME_TONE, OUTCOME_WORD, preferOptions, runClock, runDay, runReason, runsOnce, runTimes, scheduleBySession, type ScheduleGrouping, scheduleLane, scheduleLanes, scheduleListing, scheduleMark, scheduleOf, scheduleProject, scheduleRowLabel, scheduleSections, scheduleSessions, type ScheduleSort, sessionFolder, unreadKey, unreadName, waitingRunsFor } from './schedules';
import * as fx from './testing/fixtures';
import type { BotItem, DevicesView, Schedule, ScheduleItem } from './types';

const NOW = Date.UTC(2026, 9, 20, 12, 0);
const HOUR = 3_600_000;

function item(over: Partial<ScheduleItem>): ScheduleItem {
  return { ...blankSchedule('/Users/me/projects/northwind-app'), id: 's-1', name: 'Triage', whenWords: 'Weekdays at 9:00', runs: [], asked: 0, ...over };
}

const UNGROUPED: ScheduleGrouping = { by: 'none', lanes: [], opened: new Set(), whole: false };
/** The view's first schedule, listed in that order with no groups. */
const firstOf = (items: ScheduleItem[], sort: ScheduleSort = 'next') => firstSchedule(scheduleListing(items, sort, UNGROUPED))?.id;

describe('schedules', () => {
  it('says a watch’s last look failed until one works, and not while nothing looks', () => {
    const when = { kind: 'watch', command: './mail', every: '1m', mode: 'lines' } as const;
    const check = { at: NOW, ok: false, said: 'Signed out.', failures: 1, since: NOW };
    expect(lookFailed(item({ when, check }))).toBe(true);
    expect(lookFailed(item({ when, check: { ...check, ok: true } }))).toBe(false);
    expect(lookFailed(item({ when }))).toBe(false);
    expect(lookFailed(item({ when, check, paused: true }))).toBe(false);
    expect(lookFailed(item({ when, check, botPaused: true }))).toBe(false);
    expect(lookFailed(item({ when, check, finished: NOW }))).toBe(false);
  });

  it('says when one runs next', () => {
    expect(nextWords(item({ nextAt: NOW + 2 * HOUR }), NOW)).toBe('Next in 2h');
    expect(nextWords(item({ nextAt: NOW - 1000 }), NOW)).toBe('Due now');
    expect(nextWords(item({ nextAt: NOW + 2 * HOUR, paused: true }), NOW)).toBe('Paused');
    expect(nextWords(item({ when: { kind: 'watch', command: 'gh run list', every: '5m', mode: 'lines' }, nextAt: NOW + 5 * 60_000 }), NOW)).toBe('Looks in 5m');
    expect(nextWords(item({ when: { kind: 'fired' }, nextAt: undefined }), NOW)).toBe('');
    // On spare usage, a chance, not a time.
    expect(nextWords(item({ when: { kind: 'spare', left: 30, before: '8h' }, nextAt: NOW + 3 * HOUR }), NOW)).toBe('Next chance in 3h');
    expect(nextWords(item({ when: { kind: 'spare', left: 30, before: '8h' }, nextAt: undefined }), NOW)).toBe('');
  });

  // The engine holds one back whose shell commands an agent gave it (schedules/asks.rs).
  it('says its shell commands wait for you, or that you didn’t allow them, before anything else', () => {
    const ask = { id: 'schedule-ask-1', session: 'claude:claude:a', at: NOW };
    const waits = item({ nextAt: undefined, commandAsk: ask });
    expect(commandStand(waits)).toMatchObject({ denied: false, text: 'Waits for your OK' });
    expect(nextWords(waits, NOW, 'strip')).toBe('Waits for your OK');
    // Its row's chip says it.
    expect(nextWords(waits, NOW)).toBe('');
    const no = item({ nextAt: undefined, commandAsk: { ...ask, deniedAt: NOW } });
    expect(commandStand(no)).toMatchObject({ denied: true, text: 'Not allowed' });
    expect(commandStand(item({}))).toBeNull();
    // One you didn't allow is off, so it's listed with those; one that waits is where it will run.
    const sections = scheduleSections([{ ...waits, id: 's-waits' }, { ...no, id: 's-no' }], 'next');
    expect(sections.paused.map((s) => s.id)).toEqual(['s-no']);
    expect(sections.active.map((s) => s.id)).toEqual(['s-waits']);
  });

  it('says when one runs next on the strip over its panel, beside the queue’s Next', () => {
    const strip = (over: Partial<ScheduleItem>) => nextWords(item(over), NOW, 'strip');
    expect(strip({ nextAt: NOW + 2 * HOUR })).toBe('Next run in 2h');
    expect(strip({ when: { kind: 'watch', command: 'gh run list', every: '5m', mode: 'lines' }, nextAt: NOW + 5 * 60_000 })).toBe('Next look in 5m');
    expect(strip({ nextAt: NOW - 1000 })).toBe('Due now');
    expect(strip({ nextAt: NOW + 2 * HOUR, paused: true })).toBe('Paused');
    expect(strip({ finished: 100, nextAt: NOW + HOUR })).toBe('Finished');
    expect(strip({ when: { kind: 'fired' }, nextAt: undefined })).toBe('Runs when it’s fired');
    expect(strip({ nextAt: undefined })).toBe('');
    expect(strip({ when: { kind: 'spare', left: 30, before: '8h' }, nextAt: NOW + 3 * HOUR })).toBe('Next chance in 3h');
    expect(strip({ when: { kind: 'spare', left: 30, before: '8h' }, nextAt: undefined })).toBe('Waits for an account with room');
    // One that can't run says so, as its panel's tag does, whatever its time or how it's run.
    expect(strip({ when: { kind: 'fired' }, nextAt: undefined, problem: 'Its worktree is gone' })).toBe('Can’t run');
    expect(strip({ nextAt: NOW + 2 * HOUR, paused: true, problem: 'Its worktree is gone' })).toBe('Can’t run');
    // Its row keeps its own words.
    expect(nextWords(item({ nextAt: NOW + 2 * HOUR, problem: 'Its worktree is gone' }), NOW)).toBe('Next in 2h');
  });

  it('says what one does', () => {
    const title = (k: string) => (k === 'claude:claude:a' ? 'Fix the header' : k === 'claude:claude:old' ? 'Old title' : null);
    expect(doesWords(item({}), title)).toBe('New session in northwind-app on Auto');
    expect(doesWords(item({ run: { ...item({}).run, to: 'thread', account: 'reviewers' } }), title)).toBe('Keeps one session going in northwind-app on reviewers');
    expect(doesWords(item({ run: { ...item({}).run, folder: '', worktree: true } }), title)).toBe('New session in a chat, a new worktree each time, on Auto');
    expect(doesWords(item({ run: { ...item({}).run, to: 'session', session: 'claude:claude:a' } }), title)).toBe('Sends to “Fix the header”');
    // Moved or replaced: prefers the resolved `thread` over the original `run.session`.
    expect(doesWords(item({ run: { ...item({}).run, to: 'session', session: 'claude:claude:old' }, thread: 'claude:claude:a' }), title)).toBe('Sends to “Fix the header”');
    // Gone, a new session takes its place (runner.rs `in_place_of`), and the next runs go to that.
    expect(doesWords(item({ run: { ...item({}).run, to: 'session', session: 'gone' } }), title)).toBe('Sends to a session that’s gone, so a new one starts in northwind-app');
    expect(doesWords(item({ run: { ...item({}).run, to: 'session', session: 'gone' }, thread: 'claude:claude:a' }), title)).toBe('Sends to “Fix the header”');
    expect(doesWords(item({ run: { ...item({}).run, to: 'command', command: 'python3 prune.py' } }), title)).toBe('Runs `python3 prune.py` in northwind-app');
    expect(doesWords(item({ run: { ...item({}).run, to: 'command', folder: '', command: 'python3 prune.py' } }), title)).toBe('Runs `python3 prune.py`');
    expect(doesWords(item({ run: { ...item({}).run, to: 'bot', bot: 'b-1' } }), title, (id) => (id === 'b-1' ? 'Security obligations' : null))).toBe('Wakes the bot “Security obligations”');
    expect(doesWords(item({ run: { ...item({}).run, to: 'bot', bot: 'b-2' } }), title)).toBe('Wakes a bot that’s gone');
  });

  it('folds the finished ones apart, the latest to finish first', () => {
    const a = item({ id: 's-a', name: 'A' });
    const b = item({ id: 's-b', name: 'B', finished: 100 });
    const c = item({ id: 's-c', name: 'C', finished: 300, once: true });
    const { active, finished } = scheduleSections([a, b, c]);
    expect(active.map((x) => x.id)).toEqual(['s-a']);
    expect(finished.map((x) => x.id)).toEqual(['s-c', 's-b']);
    // A finished one runs next never, paused or not.
    expect(nextWords(item({ finished: 100, nextAt: NOW + HOUR, paused: true }), NOW)).toBe('');
  });

  it('knows which run once', () => {
    expect(runsOnce(item({}))).toBe(false);
    expect(runsOnce(item({ once: true }))).toBe(true);
    // A `once <date>` time is one too, read as the engine reads a time: any case, commas as spaces.
    expect(runsOnce(item({ when: { kind: 'time', rule: 'once 2026-10-21 15:00' } }))).toBe(true);
    expect(runsOnce(item({ when: { kind: 'time', rule: ' Once,2026-10-21 3pm' } }))).toBe(true);
    expect(runsOnce(item({ when: { kind: 'time', rule: 'weekdays 9:00' } }))).toBe(false);
    // Only a time is read that way: a watch's command may start with any word.
    expect(runsOnce(item({ when: { kind: 'watch', command: 'once', every: '5m', mode: 'lines' } }))).toBe(false);
  });

  it('lists the ones that run once apart, the next to come first', () => {
    const watch = { kind: 'watch' as const, command: './deploys', every: '5m', mode: 'lines' as const };
    const daily = item({ id: 's-daily', nextAt: NOW + HOUR });
    const later = item({ id: 's-later', once: true, nextAt: NOW + 5 * HOUR });
    // A watch's next look is no run, however soon.
    const deploy = item({ id: 's-deploy', once: true, when: watch, nextAt: NOW + 60_000 });
    const dated = item({ id: 's-dated', when: { kind: 'time', rule: 'once 2026-10-20 15:00' }, nextAt: NOW + 3 * HOUR });
    const paused = item({ id: 's-paused', once: true, paused: true });
    const weekly = item({ id: 's-weekly', when: { kind: 'time', rule: 'mon 10:00' }, nextAt: NOW + 30 * 60_000 });
    const done = item({ id: 's-done', once: true, finished: 100 });
    const { active, oneOff, paused: off, finished } = scheduleSections([daily, later, deploy, dated, paused, weekly, done]);
    // The ones that go on running come the same way, by default.
    expect(active.map((x) => x.id)).toEqual(['s-weekly', 's-daily']);
    expect(oneOff.map((x) => x.id)).toEqual(['s-dated', 's-later', 's-deploy']);
    // A paused one-off is with the paused.
    expect(off.map((x) => x.id)).toEqual(['s-paused']);
    expect(finished.map((x) => x.id)).toEqual(['s-done']);
    // Until one is picked the view shows the first it lists, not the first there is.
    expect(firstOf([done, later, dated, daily])).toBe('s-daily');
    expect(firstOf([done, later, dated])).toBe('s-dated');
    expect(firstOf([done])).toBe('s-done');
    expect(firstOf([])).toBeUndefined();
  });

  it('orders them as the View menu says, the finished the latest to finish first whatever it says', () => {
    const run = (at: number) => ({ at, why: '9:00', outcome: 'started' as const, said: '' });
    const watch = { kind: 'watch' as const, command: './deploys', every: '5m', mode: 'lines' as const };
    const triage = item({ id: 's-triage', name: 'Triage', createdAt: 1, nextAt: NOW + 5 * HOUR, runs: [run(NOW - 3 * HOUR)] });
    const deploys = item({ id: 's-deploys', name: 'deploys', createdAt: 2, when: watch, nextAt: NOW + 60_000, runs: [run(NOW - HOUR)] });
    const standup = item({ id: 's-standup', name: 'Standup 10', createdAt: 3, nextAt: NOW + HOUR });
    const paused = item({ id: 's-paused', name: 'Standup 9', createdAt: 4, nextAt: NOW + 30 * 60_000, paused: true, runs: [run(NOW - 2 * HOUR)] });
    const done = item({ id: 's-done', name: 'Archive', createdAt: 5, finished: 100 });
    const xs = [triage, deploys, standup, paused, done];
    const standup9 = item({ id: 's-standup9', name: 'Standup 9', createdAt: 6, nextAt: NOW + 20 * 60_000 });
    const all = [...xs, standup9];
    const order = (sort: ScheduleSort) => scheduleSections(all, sort).active.map((x) => x.id);
    // The next run first; a watch's next look is no run, so it comes after, as they were made.
    expect(order('next')).toEqual(['s-standup9', 's-standup', 's-triage', 's-deploys']);
    // The latest run first, the ones that haven't run after.
    expect(order('last')).toEqual(['s-deploys', 's-triage', 's-standup', 's-standup9']);
    expect(order('added')).toEqual(['s-standup9', 's-standup', 's-deploys', 's-triage']);
    // By name in any case, numbers as numbers: 9 before 10.
    expect(order('name')).toEqual(['s-deploys', 's-standup9', 's-standup', 's-triage']);
    // The paused are apart, in the same order; a paused one's time is no run.
    expect(scheduleSections([...all, item({ id: 's-off', name: 'A', createdAt: 0, paused: true })], 'name').paused.map((x) => x.id)).toEqual(['s-off', 's-paused']);
    expect(scheduleSections([...all, item({ id: 's-off', createdAt: 0, paused: true })], 'next').paused.map((x) => x.id)).toEqual(['s-off', 's-paused']);
    expect(scheduleSections(xs, 'name').finished.map((x) => x.id)).toEqual(['s-done']);
    expect(firstOf(xs, 'name')).toBe('s-deploys');
    // One paused is listed after the rest, so it's the first shown only when it's all there is.
    expect(firstOf([paused, done])).toBe('s-paused');
    // The ones it can't tell apart come as they were made, not as the file has them: one your
    // machines share is added to it as it arrives.
    const shared = item({ id: 's-shared', createdAt: 0, when: watch });
    expect(scheduleSections([...xs, shared], 'next').active.map((x) => x.id)).toEqual(['s-standup', 's-triage', 's-shared', 's-deploys']);
  });

  it('says why a run ran only where that says more than its time', () => {
    expect(runReason('9:00')).toEqual({ why: null, line: null, late: false });
    expect(runReason('21:30, late')).toEqual({ why: null, line: null, late: true });
    // Sent once its session's turn ended, later than its time: its line leaves it, opened it says it.
    expect(runReason('its 9:00 run')).toEqual({ why: 'its 9:00 run', line: null, late: false });
    expect(runReason('Run now')).toEqual({ why: 'Run now', line: 'Run now', late: false });
    // A watch's find, on its line without what every run of a watch starts with.
    expect(runReason('Its watch found: DEPLOY rolled out 21:55')).toEqual({ why: 'Its watch found: DEPLOY rolled out 21:55', line: 'DEPLOY rolled out 21:55', late: false });
    expect(runReason('Its watch found 3 new').line).toBe('Its watch found 3 new');
    // Another machine's time it took is more than its time.
    expect(runReason('9:00, as Mac mini didn’t take it').why).toBe('9:00, as Mac mini didn’t take it');
  });

  it('says the day a run was on', () => {
    const at = (y: number, m: number, d: number, h = 9) => new Date(y, m, d, h).getTime();
    const now = at(2026, 11, 7, 12);
    expect(runDay(at(2026, 11, 7, 0), now)).toBe('Today');
    expect(runDay(at(2026, 11, 6, 23), now)).toBe('Yesterday');
    expect(runDay(at(2026, 11, 4), now)).toBe('Fri');
    expect(runDay(at(2026, 11, 1), now)).toBe('Tue');
    expect(runDay(at(2026, 10, 30), now)).toBe('Nov 30');
  });

  it('times in a row skipped for the same reason are how many and since when, its day where that’s another', () => {
    const at = (day: number, hour: number, minute: number) => new Date(2026, 10, day, hour, minute).getTime();
    const now = at(7, 16, 0);
    const line = (r: { at: number; times?: number; since?: number }) => runTimes(r, now);
    expect(line({ at: at(7, 15, 40), times: 12, since: at(7, 13, 5) })).toBe('12 times since 13:05');
    expect(line({ at: at(7, 15, 40), times: 300, since: at(6, 9, 0) })).toBe('300 times since yesterday 9:00');
    expect(line({ at: at(7, 15, 40), times: 900, since: at(4, 9, 0) })).toBe('900 times since Wed 9:00');
    expect(line({ at: at(6, 15, 40), times: 2, since: at(6, 15, 35) })).toBe('2 times since 15:35');
    expect(line({ at: at(7, 15, 40) })).toBeNull();
  });

  it('says a run’s time on the clock its schedule’s times are written on', () => {
    expect(runClock(new Date(2026, 11, 7, 9, 5).getTime())).toBe('9:05');
    expect(runClock(new Date(2026, 11, 7, 21, 30).getTime())).toBe('21:30');
    expect(runClock(new Date(2026, 11, 7, 0, 0).getTime())).toBe('0:00');
  });

  it('tells a run that went as it should from one that waits, did nothing or failed', () => {
    for (const o of Object.keys(OUTCOME_WORD) as (keyof typeof OUTCOME_WORD)[]) expect(OUTCOME_TONE[o]).toBeDefined();
    expect([OUTCOME_TONE.started, OUTCOME_TONE.sent, OUTCOME_TONE.resumed, OUTCOME_TONE.ran]).toEqual(['done', 'done', 'done', 'done']);
    expect([OUTCOME_TONE.queued, OUTCOME_TONE.skipped, OUTCOME_TONE.missed, OUTCOME_TONE.failed]).toEqual(['waits', 'none', 'none', 'failed']);
  });

  it('saves whether it runs once', () => {
    expect(blankSchedule('/w').once).toBe(false);
    expect(scheduleOf(item({ once: true, finishedAt: 5 })).once).toBe(true);
    // An orchestrator stays one through an edit, its leave to message and start sessions with it.
    expect(scheduleOf(item({ orchestrates: { project: 'Atlas', send: true } })).orchestrates).toEqual({ project: 'Atlas', send: true });
    expect('orchestrates' in scheduleOf(item({}))).toBe(false);
  });

  it('knows which schedule a session came from', () => {
    const a = item({ id: 's-a', name: 'A', runs: [{ at: 10, why: '9:00', outcome: 'started', said: '', session: 'k1' }, { at: 5, why: '9:00', outcome: 'skipped', said: '', session: 'k2' }] });
    const b = item({ id: 's-b', name: 'B', thread: 'k3', runs: [{ at: 20, why: '9:00', outcome: 'started', said: '', session: 'k1' }] });
    const by = scheduleBySession([a, b]);
    expect(by.get('k1')).toEqual({ id: 's-b', name: 'B' });
    expect(by.has('k2')).toBe(false);
    expect(by.get('k3')).toEqual({ id: 's-b', name: 'B' });
  });

  it('saves only what a schedule is', () => {
    const saved = scheduleOf(item({ problem: 'x', nextAt: 1, check: { at: 1, ok: true, said: '', failures: 0 }, runsOn: { kind: 'one', prefer: 'bb' }, runsOnWords: 'Next on Mini' }));
    expect(Object.keys(saved)).not.toContain('problem');
    expect(Object.keys(saved)).not.toContain('runs');
    expect(Object.keys(saved)).not.toContain('runsOnWords');
    expect(saved.name).toBe('Triage');
    // Which machines run it stays as it was: an edit doesn't make it this machine's alone.
    expect(saved.runsOn).toEqual({ kind: 'one', prefer: 'bb' });
  });

  it('writes the command that fires one', () => {
    expect(fireCommand('deploys')).toBe("codealong schedule fire deploys --key <what it's for> --title <what happened>");
    expect(fireCommand('After a deploy')).toContain('fire "After a deploy" --key');
  });

  // Two projects' worktrees, another Mac's, a hidden one and the chats.
  const main = fx.lane({ id: '/w/app', callsign: 'app', origin: 'main', project: 'Northwind', lastActivity: fx.NOW - 5 * HOUR, sessions: [fx.session({ key: 'claude:claude:a', lastActivity: fx.NOW - 3 * HOUR })] });
  const otter = fx.lane({
    id: '/w/brave-otter',
    project: 'Northwind',
    lastActivity: fx.NOW - HOUR,
    sessions: [fx.session({ key: 'claude:claude:b', lastActivity: fx.NOW - HOUR }), fx.session({ key: 'codex:codex:c', lastActivity: fx.NOW - 2 * HOUR }), fx.session({ key: 'claude:claude:old', archived: true })],
  });
  const atlas = fx.lane({ id: '/w/atlas', callsign: 'atlas', origin: 'main', project: 'Atlas', lastActivity: fx.NOW, sessions: [fx.session({ key: 'claude:claude:d', lastActivity: fx.NOW - 10 * HOUR })] });
  const away = fx.lane({ id: '@mini:/w/app', path: '/w/app', project: 'Northwind', device: { id: 'mini', name: 'mini' } as never, sessions: [fx.session({ key: '@mini:claude:claude:e', lastActivity: fx.NOW })] });
  const hidden = fx.lane({ id: '/w/old', project: 'Northwind', hidden: true });
  const chats = fx.lane({ id: 'chats', path: '/Users/me/.codealong/chats', project: 'No project', startsChats: true, sessions: [fx.session({ key: 'claude:claude:chat', lastActivity: fx.NOW - 30 * 60_000 })] });
  const lanes = [main, otter, atlas, away, hidden, chats];
  const sendsTo = (session: string, folder = ''): Pick<Schedule, 'run'> => ({ run: { ...blankSchedule(folder).run, to: 'session', session } });

  it('runs in its worktree, else its session’s, on this Mac', () => {
    expect(scheduleLane(blankSchedule('/w/atlas'), lanes, [])?.id).toBe('/w/atlas');
    expect(scheduleLane(sendsTo('claude:claude:b'), lanes, [])?.id).toBe('/w/brave-otter');
    expect(scheduleLane(sendsTo('claude:claude:b', '/w/atlas'), lanes, [])?.id).toBe('/w/atlas');
    // A chat of its own, a chat's session, another Mac's, and one that's gone are in none here.
    expect(scheduleLane(blankSchedule(''), lanes, [])).toBeNull();
    expect(scheduleLane(sendsTo('claude:claude:chat'), lanes, [])).toBeNull();
    expect(scheduleLane(sendsTo('@mini:claude:claude:e'), lanes, [])).toBeNull();
    expect(scheduleLane(blankSchedule('/w/gone'), lanes, [])).toBeNull();
  });

  // A bot that starts its sessions in atlas, one in a chat of its own, and the schedules waking them.
  const ops = fx.bot({ id: 'b-ops', name: 'Ops', worktree: '/w/atlas', project: 'Atlas' });
  const chatty = fx.bot({ id: 'b-chat', name: 'Chatty' });
  const wakes = (bot: string, folder = ''): Pick<Schedule, 'run'> & { runsIn?: string } => ({ run: { ...blankSchedule(folder).run, to: 'bot', bot } });

  it('runs where the bot it wakes works, when it has no worktree of its own', () => {
    expect(scheduleLane(wakes('b-ops'), lanes, [ops])?.id).toBe('/w/atlas');
    expect(scheduleProject(wakes('b-ops'), lanes, [ops])).toBe('Atlas');
    // Its own worktree, where its watch looks, comes first.
    expect(scheduleLane(wakes('b-ops', '/w/app'), lanes, [ops])?.id).toBe('/w/app');
    // A bot in a chat of its own, one that's gone, or bots not said, are in none.
    expect(scheduleLane(wakes('b-chat'), lanes, [ops, chatty])).toBeNull();
    expect(scheduleProject(wakes('b-gone'), lanes, [ops])).toBeNull();
    expect(scheduleProject(wakes('b-ops'), lanes, undefined)).toBeNull();
  });

  it('groups them under project, repo or worktree, alphabetically by default or in custom order', () => {
    const at = (id: string, folder: string, over: Partial<ScheduleItem> = {}) => item({ ...blankSchedule(folder), id, name: id, whenWords: '', runs: [], asked: 0, ...over });
    const xs = [
      at('s-atlas', '/w/atlas', { nextAt: NOW + HOUR }),
      at('s-chat', '', { nextAt: NOW + 2 * HOUR }),
      at('s-otter', '/w/brave-otter', { nextAt: NOW + 3 * HOUR }),
      at('s-app', '/w/app', { nextAt: NOW + 4 * HOUR }),
      at('s-once', '/w/atlas', { once: true, nextAt: NOW + 5 * HOUR }),
      at('s-done', '/w/atlas', { finished: 100 }),
    ];
    const grouping = (by: ScheduleGrouping['by'], order?: string[]): ScheduleGrouping => ({ by, lanes, order, opened: new Set(), whole: false });
    const fmt = (gs: { key: string; rows: ScheduleItem[] }[]) => gs.map((g) => `${g.key || 'none'} ${g.rows.map((x) => x.id).join(' ')}`).join(', ');
    expect(scheduleListing(xs, 'next', UNGROUPED).grouped).toBeNull();
    // Each worktree alphabetically: otter ('app') before atlas ('main', Atlas) before main ('main', Northwind),
    // none last; one-offs and finished apart.
    const byWt = scheduleListing(xs, 'next', grouping('worktree')).grouped!;
    expect(fmt(byWt.groups)).toBe('/w/brave-otter s-otter, /w/atlas s-atlas, /w/app s-app, none s-chat');
    expect(byWt.apart.map((s) => `${s.id}: ${fmt(s.groups)}`)).toEqual(['oneOff: /w/atlas s-once', 'finished: /w/atlas s-done']);
    // By project: Atlas before Northwind, chat last under none.
    const byProject = scheduleListing(xs, 'next', grouping('project')).grouped!;
    expect(fmt(byProject.groups)).toBe('Atlas s-atlas, Northwind s-otter s-app, none s-chat');
    // By repo, the worktrees of one repo are one group (the fixtures' are all acme/app's).
    const byRepo = scheduleListing(xs, 'next', grouping('repo'));
    expect(byRepo.grouped?.groups.map((g) => g.rows.map((x) => x.id).join(' '))).toEqual(['s-atlas s-otter s-app', 's-chat']);
    // Custom order leads, and the view's first schedule is its first.
    const ordered = scheduleListing(xs, 'next', grouping('worktree', ['/w/app']));
    expect(ordered.grouped?.groups.map((g) => g.key)).toEqual(['/w/app', '/w/brave-otter', '/w/atlas', '']);
    expect(firstSchedule(ordered)?.id).toBe('s-app');
    // A group lists five and folds the rest, but never one with a session at work under it.
    const many = Array.from({ length: 7 }, (_, i) => at(`s-${i}`, '/w/atlas', { nextAt: NOW + i * HOUR }));
    const folded = scheduleListing(many, 'next', { ...grouping('worktree'), awake: (x) => x.id === 's-6' });
    const g = folded.grouped?.groups[0];
    expect(g?.rows.map((x) => x.id)).toEqual(['s-0', 's-1', 's-2', 's-3', 's-4', 's-6']);
    expect(g?.folded).toBe(1);
  });

  it('groups them under the bot each wakes, alphabetically or in custom order, the rest last', () => {
    const at = (id: string, over: Partial<ScheduleItem> = {}) => item({ id, name: id, ...over });
    const xs = [
      at('s-perf', { ...wakes('b-ops'), nextAt: NOW + HOUR }),
      at('s-new', { nextAt: NOW + 2 * HOUR }),
      at('s-chat', { ...wakes('b-chat'), nextAt: NOW + 3 * HOUR }),
      at('s-ci', { ...wakes('b-ops'), nextAt: NOW + 4 * HOUR }),
      at('s-gone', { ...wakes('b-gone'), nextAt: NOW + 5 * HOUR }),
      at('s-paused', { ...wakes('b-ops'), paused: true }),
    ];
    const byBot = (order?: string[]) => scheduleListing(xs, 'next', { by: 'bot', lanes, bots: [ops, chatty], order, opened: new Set(), whole: false }).grouped!;
    const fmt = (gs: { key: string; bot?: { name: string } | null; rows: ScheduleItem[] }[]) => gs.map((g) => `${g.bot?.name ?? 'none'} ${g.rows.map((x) => x.id).join(' ')}`);
    expect(fmt(byBot().groups)).toEqual(['Chatty s-chat', 'Ops s-perf s-ci', 'none s-new s-gone']);
    expect(byBot().apart.map((x) => `${x.id}: ${fmt(x.groups).join(', ')}`)).toEqual(['paused: Ops s-paused']);
    expect(fmt(byBot(['b-ops']).groups)[0]).toBe('Ops s-perf s-ci');
    expect(byBot().groups[1]).toMatchObject({ by: 'bot', key: 'b-ops', bot: { id: 'b-ops', name: 'Ops' }, lane: null, project: null });
  });

  it('runs in the worktree the engine found for a folder written from your home', () => {
    const kestrel = fx.lane({ id: '/Users/me/code/kestrel', project: 'Kestrel' });
    const theirs = fx.lane({ id: '/Users/sam/code/kestrel', project: 'Kestrel' });
    const shared = { ...blankSchedule('~/code/kestrel'), worktree: '/Users/me/code/kestrel' };
    expect(scheduleLane(shared, [theirs, kestrel], [])?.id).toBe('/Users/me/code/kestrel');
    expect(scheduleProject(shared, [theirs, kestrel], [])).toBe('Kestrel');
    // The view doesn't read `~` itself: which home it is is the engine's to say.
    expect(scheduleLane(blankSchedule('~/code/kestrel'), [theirs, kestrel], [])).toBeNull();
  });

  it('offers this Mac’s worktrees, not its chats', () => {
    expect(scheduleLanes(lanes).map((l) => l.id)).toEqual(['/w/app', '/w/brave-otter', '/w/atlas']);
  });

  it('offers the sessions in its worktree first, the latest first', () => {
    const { here, rest } = scheduleSessions(lanes, '/w/brave-otter', '');
    expect(here.map((p) => p.session.key)).toEqual(['claude:claude:b', 'codex:codex:c']);
    expect(rest.map((p) => p.session.key)).toEqual(['claude:claude:chat', 'claude:claude:a', 'claude:claude:d']);
    // In no worktree, they're all the rest; an archived one only once it's picked.
    expect(scheduleSessions(lanes, '', '').here).toEqual([]);
    expect(scheduleSessions(lanes, '', 'claude:claude:old').rest.map((p) => p.session.key)).toContain('claude:claude:old');
  });

  it('takes a session’s worktree as its own', () => {
    expect(sessionFolder(lanes, 'codex:codex:c')).toBe('/w/brave-otter');
    expect(sessionFolder(lanes, 'claude:claude:chat')).toBe('');
    expect(sessionFolder(lanes, 'claude:claude:gone')).toBe('');
  });

  it('is where it runs here, for one another machine shared whose checkout is elsewhere here', () => {
    const shared = { ...blankSchedule('~/code/atlas'), runsIn: '/w/atlas' };
    expect(scheduleProject(shared, lanes, [])).toBe('Atlas');
    expect(doesWords(shared, () => null)).toBe('New session in atlas on Auto');
  });

  it('is an orchestrator’s project, and All projects’ is in none', () => {
    expect(scheduleProject({ ...blankSchedule(''), orchestrates: { project: 'Atlas' } }, lanes, [])).toBe('Atlas');
    expect(scheduleProject({ ...blankSchedule('/w/atlas'), orchestrates: {} }, lanes, [])).toBeNull();
  });

  it('is in its worktree’s project, else its session’s', () => {
    expect(scheduleProject(blankSchedule('/w/atlas'), lanes, [])).toBe('Atlas');
    expect(scheduleProject(sendsTo('claude:claude:b'), lanes, [])).toBe('Northwind');
    // Its own worktree wins over its session's.
    expect(scheduleProject(sendsTo('claude:claude:b', '/w/atlas'), lanes, [])).toBe('Atlas');
    expect(scheduleProject(blankSchedule(''), lanes, [])).toBeNull();
    expect(scheduleProject(sendsTo('claude:claude:chat'), lanes, [])).toBeNull();
    expect(scheduleProject(blankSchedule('/w/gone'), lanes, [])).toBeNull();
  });

  it('offers this machine and your others to prefer, not phones', () => {
    const device = (key: string, name: string, kind: 'mac' | 'phone') => ({ key, short: key, name, color: 'blue', online: true, via: null, since: null, lastSeen: null, remoteControl: false, app: '', linkedBack: true, loading: false, usage: [], kind }) as DevicesView['devices'][number];
    const devices = { enabled: true, me: { key: 'aa', short: 'aa', name: 'Studio', tailscale: 'running', tailnet: null, address: null, iroh: 'online', remoteControl: false, error: null }, devices: [device('bb', 'Mini', 'mac'), device('cc', 'Phone', 'phone')], phones: [], found: [], asks: [], lanes: [], prSessions: {} } as DevicesView;
    expect(preferOptions(devices, '').map((o) => o.label)).toEqual(['No machine in particular', 'This machine, Studio', 'Mini']);
    expect(preferOptions(devices, 'dd').at(-1)).toEqual({ id: 'dd', label: 'A machine that’s no longer linked' });
    expect(asksRunsOn(devices, undefined)).toBe(true);
    expect(asksRunsOn({ ...devices, devices: [] }, undefined)).toBe(false);
    expect(asksRunsOn(null, { kind: 'every' })).toBe(true);
  });

  it('starts a new one in the worktree selected, else where the quick panel would', () => {
    expect(newScheduleFolder(lanes, 'Northwind', otter, [])).toBe('/w/brave-otter');
    // A selection in another project isn't this one's: its main checkout leads.
    expect(newScheduleFolder(lanes, 'Northwind', atlas, [])).toBe('/w/app');
    expect(newScheduleFolder(lanes, 'Northwind', null, ['/w/brave-otter'])).toBe('/w/brave-otter');
    expect(newScheduleFolder(lanes, ALL_PROJECTS, { ...atlas }, [])).toBe('/w/atlas');
    expect(newScheduleFolder(lanes, ALL_PROJECTS, null, [])).toBe('');
    expect(newScheduleFolder(lanes, 'Northwind', chats, [])).toBe('/w/app');
  });
});

// With no groups (asked 2026-12-21), every one that isn't finished in one list in the order picked,
// which the view draws under no heading; the finished ones keep their own.
describe('scheduleListing with no groups', () => {
  it('lists every one that isn’t finished together, in the order picked, and the finished apart', () => {
    const xs = [
      item({ id: 's-b', name: 'Bravo', nextAt: NOW + 3 * HOUR }),
      item({ id: 's-once', name: 'Alpha', once: true, nextAt: NOW + HOUR }),
      item({ id: 's-off', name: 'Charlie', paused: true, nextAt: NOW + 2 * HOUR }),
      item({ id: 's-done', name: 'Delta', finished: 100 }),
    ];
    const flat = (sort: ScheduleSort) => scheduleListing(xs, sort, { ...UNGROUPED, by: 'flat' });
    const ids = (sort: ScheduleSort) => flat(sort).sections.map((x) => [x.id, x.rows.map((r) => r.id)]);
    expect(flat('next').grouped).toBeNull();
    // Paused ones have no next run to come, so they come last by it.
    expect(ids('next')).toEqual([
      ['all', ['s-once', 's-b', 's-off']],
      ['finished', ['s-done']],
    ]);
    expect(ids('name')[0]).toEqual(['all', ['s-once', 's-b', 's-off']]);
  });
});

describe('foldingSectionOf', () => {
  it('names the folding section a schedule is listed in: Repeating, One-off, Paused or a harness’s, never Finished', () => {
    const sections = [
      { id: 'active' as const, rows: [item({ id: 's-run' })] },
      { id: 'oneOff' as const, rows: [item({ id: 's-once' })] },
      { id: 'paused' as const, rows: [item({ id: 's-off' })] },
      { id: 'finished' as const, rows: [item({ id: 's-done' })] },
    ];
    const harness = [{ key: 'claude:loop' }];
    expect(['s-run', 's-once', 's-off', 'claude:loop'].map((id) => foldingSectionOf(sections, harness, id))).toEqual(['active', 'oneOff', 'paused', 'harness']);
    // Finished shows on its own.
    expect(['s-done', 's-gone'].map((id) => foldingSectionOf(sections, harness, id))).toEqual([null, null]);
    expect(foldingSectionOf(sections, harness, null)).toBeNull();
  });
});

describe('scheduleRowLabel', () => {
  it('omits the scope suffix only for the exact generated project orchestrator title', () => {
    expect(scheduleRowLabel({ name: 'Northwind orchestrator', orchestrates: { project: 'Northwind' } })).toBe('Northwind orchestrator');
    expect(scheduleRowLabel({ name: 'Northwind Orchestrator', orchestrates: { project: 'Northwind' } })).toBe('Northwind Orchestrator');
    expect(scheduleRowLabel({ name: 'Orchestrator', orchestrates: {} })).toBe('Orchestrator, for All projects');
    expect(scheduleRowLabel({ name: 'Orchestrator', orchestrates: { project: 'Northwind' } })).toBe('Orchestrator, for Northwind');
    expect(scheduleRowLabel({ name: 'Night watch', orchestrates: { project: 'Northwind' } })).toBe('Night watch, for Northwind');
    // A custom title containing the project name as a substring inside another word still keeps its scope.
    expect(scheduleRowLabel({ name: 'Devops watch', orchestrates: { project: 'Ops' } })).toBe('Devops watch, for Ops');
    expect(scheduleRowLabel({ name: 'Daily watch', orchestrates: { project: 'AI' } })).toBe('Daily watch, for AI');
    expect(scheduleRowLabel({ name: 'Weekly hygiene' })).toBe('Weekly hygiene');
  });
});

describe('what waits for a session’s turn to end', () => {
  it('is its schedules’ waiting runs and its bot’s, the first that waited first', () => {
    const schedule = (id: string, thread: string, queued?: { at: number; why: string[] }) => ({ id, name: `S ${id}`, thread, queued, run: { prompt: `Look ${id}` } }) as unknown as ScheduleItem;
    const bot = { id: 'b-1', name: 'Security', session: 'k', queued: { at: 5, why: ['Scan: GHSA-1'], messages: ['Triage it.', 'And this.'] } } as unknown as BotItem;
    const runs = waitingRunsFor([schedule('s-1', 'k', { at: 9, why: ['9:00'] }), schedule('s-2', 'other', { at: 1, why: ['8:00'] }), schedule('s-3', 'k')], [bot], 'k');
    expect(runs).toEqual([
      { id: 'b-1', kind: 'bot', name: 'Security', text: 'Triage it.\n\nAnd this.', why: ['Scan: GHSA-1'], at: 5 },
      { id: 's-1', kind: 'schedule', name: 'S s-1', text: 'Look s-1', why: ['9:00'], at: 9 },
    ]);
    expect(waitingRunsFor(undefined, undefined, 'k')).toEqual([]);
  });
});


describe('schedules this version can’t read', () => {
  const later = { entry: 2, id: 's-2', name: 'Later', why: 'It’s a kind this version doesn’t know (someday).' };
  const bare = { entry: 5, why: 'It doesn’t read: invalid type.' };
  it('keys and names them apart from the schedules it reads', () => {
    expect([unreadKey(later), unreadKey(bare)]).toEqual(['unread:s-2', 'unread:#5']);
    expect([unreadName(later), unreadName({ entry: 3, id: 's-3' }), unreadName(bare)]).toEqual(['Later', 's-3', 'Entry 5 of schedules.json']);
  });
});

describe('scheduleMark', () => {
  const owl = { emoji: '🦉', name: 'owl' };
  const shield = { emoji: '🛡️', picture: 'shield.png', name: 'Specsec' };
  const parrot = { emoji: '🦜', name: 'parrot' };
  const stale = { emoji: '🔥', name: 'stale' };
  const botWithFace = { id: 'b-sec', name: 'Specsec', face: shield } as unknown as BotItem;
  const botPlain = { id: 'b-plain', name: 'Plain' } as unknown as BotItem;
  const botOf = (id: string) => [botWithFace, botPlain].find((b) => b.id === id);

  it('uses the schedule’s own emblem for new and thread schedules', () => {
    expect(scheduleMark(item({ id: 's-new', emblem: owl }))).toEqual({ kind: 'emblem', emblem: owl, of: 's-new' });
    expect(scheduleMark(item({ id: 's-new' }))).toBeNull();
    expect(scheduleMark(item({ id: 's-thr', run: { ...blankSchedule('').run, to: 'thread' }, emblem: owl }))).toEqual({ kind: 'emblem', emblem: owl, of: 's-thr' });
  });

  it('shows the woken bot’s face or a robot icon when it has none, never a stale schedule emblem', () => {
    const wakes = (bot: string, emblem?: typeof stale) => item({ id: 's-bot', run: { ...blankSchedule('').run, to: 'bot', bot }, emblem });
    expect(scheduleMark(wakes('b-sec', stale), { botOf })).toEqual({ kind: 'emblem', emblem: shield, of: 'b-sec' });
    expect(scheduleMark(wakes('b-plain', stale), { botOf })).toEqual({ kind: 'icon', icon: 'robot', title: 'Wakes Plain' });
    expect(scheduleMark(wakes('b-gone'), { botOf })).toEqual({ kind: 'icon', icon: 'robot', title: 'Wakes a bot' });
    // Without botOf, uses the engine-populated bot face on the item.
    expect(scheduleMark(wakes('b-sec', shield))).toEqual({ kind: 'emblem', emblem: shield, of: 'b-sec' });
  });

  it('trusts the engine-resolved emblem for session schedules (including moved/handed-over targets)', () => {
    const sends = (session: string, emblem?: typeof parrot) => item({ id: 's-send', run: { ...blankSchedule('').run, to: 'session', session }, emblem });
    expect(scheduleMark(sends('claude:claude:s1', parrot))).toEqual({ kind: 'emblem', emblem: parrot, of: 'claude:claude:s1' });
    expect(scheduleMark(sends('claude:claude:s2'))).toBeNull();
    expect(scheduleMark(sends('', parrot))).toEqual({ kind: 'emblem', emblem: parrot, of: 's-send' });
  });

  it('always shows a terminal icon for command schedules, ignoring any stale emblem', () => {
    const cmd = item({ id: 's-cmd', run: { ...blankSchedule('').run, to: 'command', command: 'echo hi' }, emblem: stale });
    expect(scheduleMark(cmd, { botOf })).toEqual({ kind: 'icon', icon: 'terminal', title: 'Runs a shell command' });
  });
});
