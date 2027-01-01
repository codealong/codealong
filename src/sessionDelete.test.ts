import { describe, expect, it } from 'vitest';
import { blankSchedule } from './schedules';
import * as fx from './testing/fixtures';
import { allHelpersOf, canDeleteSession, deleteHelpersChoice, helperDeleteSummary, scheduleDeleteWarning, schedulesTargeting, stayedWithKeptParent, uncheckedHelpersNote } from './sessionDelete';
import type { ScheduleItem } from './types';

describe('sessionDelete helpers', () => {
  const boss = fx.session({ key: 'claude:claude:boss', harness: 'claude', title: 'Ship release' });
  const working = fx.session({
    key: 'claude:claude:busy',
    harness: 'claude',
    title: 'Run tests',
    status: 'working',
    live: true,
    statusSince: 10_000,
    lastActivity: 10_000,
    helper: { parent: boss.key, report: true, yours: false },
  });
  const finished = fx.session({
    key: 'codex:codex:fin',
    harness: 'codex',
    account: 'codex',
    title: 'Review diff',
    status: 'idle',
    lastActivity: 20_000,
    helper: { parent: boss.key, report: true, yours: false },
  });
  const archived = fx.session({
    key: 'claude:claude:arch',
    harness: 'claude',
    title: 'Check docs',
    status: 'idle',
    archived: true,
    lastActivity: 30_000,
    helper: { parent: boss.key, report: false, yours: false },
  });
  const nested = fx.session({
    key: 'claude:claude:sub',
    harness: 'claude',
    title: 'Sub check',
    status: 'idle',
    archived: true,
    lastActivity: 25_000,
    helper: { parent: working.key, report: false, yours: false },
  });
  const cursorHelper = fx.session({
    key: 'cursor:cursor:cur',
    harness: 'cursor',
    account: 'cursor',
    title: 'Cursor check',
    status: 'idle',
    lastActivity: 15_000,
    helper: { parent: boss.key, report: false, yours: false },
  });

  it('collects active, archived, and nested local helpers ordered unfinished -> finished -> archived', () => {
    const remoteLane = fx.lane({
      id: '@mini:/r',
      device: { name: 'Mini', short: 'mini', color: '#888', online: true, lastSeen: 0 },
      sessions: [fx.session({ key: '@mini:claude:claude:rem', helper: { parent: boss.key, report: false, yours: false } })],
    });
    const localLane = fx.lane({ sessions: [boss, finished, working, cursorHelper] });
    const found = allHelpersOf([remoteLane, localLane], boss.key, [archived, nested]);
    expect(found.map((s) => s.key)).toEqual([working.key, finished.key, archived.key, nested.key, cursorHelper.key]);
  });

  it('handles parent cycles without looping', () => {
    const a = fx.session({ key: 'claude:claude:a', helper: { parent: 'claude:claude:b', report: false, yours: false } });
    const b = fx.session({ key: 'claude:claude:b', helper: { parent: 'claude:claude:a', report: false, yours: false } });
    expect(allHelpersOf([fx.lane({ sessions: [a, b] })], a.key).map((s) => s.key)).toEqual([b.key]);
  });

  it('identifies deletable helpers accurately', () => {
    expect(canDeleteSession(working)).toBe(true);
    expect(canDeleteSession(finished)).toBe(true);
    expect(canDeleteSession(cursorHelper)).toBe(false);
    expect(canDeleteSession({ ...working, surface: 'app' })).toBe(false);
    expect(canDeleteSession({ ...working, visitor: 'worked here' })).toBe(false);
  });

  it('computes delete/keep lists and keeps descendants of unchecked unfinished helpers', () => {
    const list = [working, finished, cursorHelper, archived, nested];
    // All checked by default: deletable ones go to delete, non-deletable finished is neither.
    expect(deleteHelpersChoice(list, new Set())).toEqual({
      delete: [working.key, finished.key, archived.key, nested.key],
      keep: [],
    });

    // Unchecking the unfinished helper keeps it and disables its descendant so both stay together.
    const kept = new Set([working.key]);
    const stayed = stayedWithKeptParent(list, kept);
    expect(stayed.get(nested.key)).toBe('Run tests');
    expect(deleteHelpersChoice(list, kept)).toEqual({
      delete: [finished.key, archived.key],
      keep: [working.key],
    });

    // Unchecking a finished helper keeps it out of both delete and keep (so it archives only).
    expect(deleteHelpersChoice(list, new Set([finished.key]))).toEqual({
      delete: [working.key, archived.key, nested.key],
      keep: [],
    });
  });

  it('formats per-helper summaries and unchecked notes clearly', () => {
    const now = 10_000 + 4 * 60_000;
    const claudeApp = { ...finished, harness: 'claude' as const, account: 'claude', surface: 'app' as const };
    expect(helperDeleteSummary(working, now, true)).toBe('working for 4m · claude');
    expect(helperDeleteSummary(finished, now, true)).toBe('finished · codex');
    expect(helperDeleteSummary(archived, now, true)).toBe('archived · claude');
    expect(helperDeleteSummary(cursorHelper, now, false)).toBe('finished · cursor · archived only (Cursor can’t delete)');
    expect(helperDeleteSummary(claudeApp, now, false)).toBe('finished · claude · archived only (the Claude app can’t delete)');
    expect(helperDeleteSummary(nested, now, true, 'Run tests')).toBe('stays with “Run tests” · claude');

    const list = [working, finished, archived, nested];
    expect(uncheckedHelpersNote(list, new Set(), new Map())).toBeNull();
    expect(uncheckedHelpersNote(list, new Set([working.key]), stayedWithKeptParent(list, new Set([working.key])))).toBe(
      'Unchecked unfinished helpers become sessions of your own.',
    );
    expect(uncheckedHelpersNote(list, new Set([finished.key]), new Map())).toBe('Unchecked helpers aren’t deleted: they’re archived instead.');
    expect(uncheckedHelpersNote(list, new Set([archived.key]), new Map())).toBe('Unchecked helpers aren’t deleted and stay archived.');
    expect(uncheckedHelpersNote(list, new Set([working.key, finished.key]), stayedWithKeptParent(list, new Set([working.key, finished.key])))).toBe(
      'Unchecked helpers aren’t deleted: unfinished ones become sessions of your own, and finished ones are archived.',
    );
    expect(uncheckedHelpersNote(list, new Set([working.key, finished.key, archived.key]), stayedWithKeptParent(list, new Set([working.key, finished.key, archived.key])))).toBe(
      'Unchecked helpers aren’t deleted: unfinished ones become sessions of your own, finished ones are archived, and archived ones stay archived.',
    );
  });

  it('finds unfinished schedules targeting a session and builds clear delete warnings', () => {
    const sched = (over: Partial<ScheduleItem> & { id: string; name: string }): ScheduleItem => ({
      ...blankSchedule('/r'),
      whenWords: 'Daily at 9:00',
      runs: [],
      asked: 0,
      ...over,
    });
    const direct = sched({ id: 's1', name: 'Morning follow-up', run: { ...blankSchedule('/r').run, to: 'session', session: boss.key } });
    const paused = sched({ id: 's2', name: 'Paused check', paused: true, run: { ...blankSchedule('/r').run, to: 'session', session: boss.key } });
    const moved = sched({ id: 's3', name: 'Moved check', thread: boss.key, run: { ...blankSchedule('/r').run, to: 'session', session: 'claude:claude:old' } });
    const movedAway = sched({ id: 's4', name: 'Already moved', thread: 'codex:codex:elsewhere', run: { ...blankSchedule('/r').run, to: 'session', session: boss.key } });
    const done = sched({ id: 's5', name: 'Finished once', finished: 1000, run: { ...blankSchedule('/r').run, to: 'session', session: boss.key } });
    const thread = sched({ id: 's6', name: 'Thread sched', thread: boss.key, run: { ...blankSchedule('/r').run, to: 'thread' } });

    const hits = schedulesTargeting([direct, paused, moved, movedAway, done, thread], boss.key);
    expect(hits.map((s) => s.id)).toEqual(['s1', 's2', 's3']);
    expect(scheduleDeleteWarning([])).toBeNull();
    expect(scheduleDeleteWarning([direct])).toBe(
      'The schedule “Morning follow-up” sends to this session. Its next run will start a fresh session without this conversation.',
    );
    expect(scheduleDeleteWarning([paused])).toBe(
      'The paused schedule “Paused check” points at this session. If resumed, its next run will start a fresh session without this conversation.',
    );
    expect(scheduleDeleteWarning([direct, paused])).toBe(
      'These schedules still send to this session: “Morning follow-up” and “Paused check”. Their next runs will start fresh sessions without this conversation.',
    );
    expect(scheduleDeleteWarning([direct, paused, moved])).toBe(
      'These schedules still send to this session: “Morning follow-up”, “Paused check”, and 1 more. Their next runs will start fresh sessions without this conversation.',
    );
  });
});
