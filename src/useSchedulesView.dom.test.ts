// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { act, engine, mountHook } from './testing/dom';
import { ALL_PROJECTS } from './quick';
import { blankSchedule } from './schedules';
import * as fx from './testing/fixtures';
import type { Board, ScheduleItem } from './types';
import { useSchedulesView, type SchedulesViewInput } from './useSchedulesView';

// The Schedules view's selection through a pause: a paused schedule moves under Paused
// (schedules.ts `scheduleSections`), and the panel stays on the one its switch was pressed in.

const item = (id: string, name: string, paused = false): ScheduleItem => ({ ...blankSchedule(''), id, name, paused, whenWords: 'Weekdays at 9:00', runs: [], asked: 0 });

const input = (board: Board): SchedulesViewInput => ({
  view: 'schedules',
  board,
  current: ALL_PROJECTS,
  query: '',
  homes: new Map(),
  allHomes: new Map(),
  selectedLane: null,
  scheduleSort: 'name',
  scheduleGroup: 'none',
  openScheduleGroups: new Set(),
  report: { error: () => {}, info: () => {} },
  setToast: () => {},
  open: () => {},
});

describe('pausing the schedule the panel shows', () => {
  it('keeps the panel on it when none was picked, and a second press resumes the same one', async () => {
    engine.answer('schedule_op', null);
    engine.answer('harness_schedules', []);
    const view = mountHook(useSchedulesView, input(fx.board({ schedules: [item('s-alpha', 'Alpha'), item('s-bravo', 'Bravo')] })));
    // None picked: the panel shows the first listed.
    expect(view.current.selectedSchedule?.id).toBe('s-alpha');
    await act(async () => view.current.pauseSchedule(view.current.selectedSchedule!, true));
    // Its board comes back with it paused, under Paused, after Bravo.
    view.rerender(input(fx.board({ schedules: [item('s-alpha', 'Alpha', true), item('s-bravo', 'Bravo')] })));
    expect(view.current.selectedSchedule?.id).toBe('s-alpha');
    expect(view.current.selectedSchedule?.paused).toBe(true);
    await act(async () => view.current.pauseSchedule(view.current.selectedSchedule!, false));
    const ops = engine.sent('schedule_op').map((a) => a.op);
    expect(ops).toEqual([
      { op: 'pause', id: 's-alpha', paused: true },
      { op: 'pause', id: 's-alpha', paused: false },
    ]);
  });

  it('leaves the selection alone for one paused from another row’s menu', async () => {
    engine.answer('schedule_op', null);
    engine.answer('harness_schedules', []);
    const view = mountHook(useSchedulesView, input(fx.board({ schedules: [item('s-alpha', 'Alpha'), item('s-bravo', 'Bravo')] })));
    await act(async () => view.current.pauseSchedule(item('s-bravo', 'Bravo'), true));
    view.rerender(input(fx.board({ schedules: [item('s-alpha', 'Alpha'), item('s-bravo', 'Bravo', true)] })));
    expect(view.current.selectedSchedule?.id).toBe('s-alpha');
  });
});
