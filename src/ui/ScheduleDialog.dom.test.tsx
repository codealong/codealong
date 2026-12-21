// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { act, engine } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import { blankSchedule } from '../schedules';
import * as fx from '../testing/fixtures';
import type { Schedule, ScheduleOp } from '../types';
import { ScheduleDialog } from './ScheduleDialog';

describe('ScheduleDialog watch + command editors', () => {
  it('gives the watch command and action command distinct labels and edits each independently', async () => {
    engine.answer('schedule_times', { words: '', next: [] });
    engine.answer('schedule_op', (args: Record<string, unknown>) => {
      const op = args.op as ScheduleOp;
      return op.op === 'save' ? op.schedule : null;
    });

    const initial: Schedule = {
      ...blankSchedule('/w/app'),
      id: 's-watch-cmd',
      name: 'Watch and run',
      when: { kind: 'watch', command: 'echo watch-old', every: '5m', mode: 'lines' },
      run: { ...blankSchedule('/w/app').run, to: 'command', command: 'echo action-old' },
    };
    const board = fx.board({ lanes: [fx.lane({ id: '/w/app', path: '/w/app' })] });
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);

    await act(async () => {
      root.render(<ScheduleDialog schedule={initial} board={board} devices={null} now={fx.NOW} onClose={() => {}} onSaved={() => {}} />);
    });

    const watchBox = el.querySelector<HTMLTextAreaElement>('textarea[aria-label="The command it runs"]');
    const actionBox = el.querySelector<HTMLTextAreaElement>('textarea[aria-label="Command to run when triggered"]');
    expect(watchBox).not.toBeNull();
    expect(actionBox).not.toBeNull();
    expect(watchBox).not.toBe(actionBox);
    expect(watchBox!.value).toBe('echo watch-old');
    expect(actionBox!.value).toBe('echo action-old');

    const setValue = (input: HTMLTextAreaElement, value: string) => {
      const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!;
      setter.call(input, value);
      input.dispatchEvent(new Event('input', { bubbles: true }));
    };

    await act(async () => setValue(watchBox!, 'echo watch-new'));
    expect(watchBox!.value).toBe('echo watch-new');
    expect(actionBox!.value).toBe('echo action-old');

    await act(async () => setValue(actionBox!, 'echo action-new'));
    expect(watchBox!.value).toBe('echo watch-new');
    expect(actionBox!.value).toBe('echo action-new');

    const submit = el.querySelector<HTMLButtonElement>('button[type="submit"]')!;
    await act(async () => {
      submit.click();
    });

    const ops = engine.sent('schedule_op').map((a) => a.op as ScheduleOp);
    expect(ops).toHaveLength(1);
    const op = ops[0];
    expect(op.op).toBe('save');
    if (op.op === 'save') {
      expect(op.schedule.when).toEqual({ kind: 'watch', command: 'echo watch-new', every: '5m', mode: 'lines' });
      expect(op.schedule.run.to).toBe('command');
      expect(op.schedule.run.command).toBe('echo action-new');
    }

    await act(async () => root.unmount());
    el.remove();
  });
});

describe('ScheduleDialog on spare usage', () => {
  const button = (el: HTMLElement, group: string, label: string) => [...el.querySelectorAll<HTMLButtonElement>(`[aria-label="${group}"] button`)].find((b) => b.textContent === label);

  it('starts a new session each time on one machine, and saves how much is left and how soon', async () => {
    engine.answer('schedule_times', { words: '', next: [] });
    engine.answer('schedule_op', (args: Record<string, unknown>) => {
      const op = args.op as ScheduleOp;
      return op.op === 'save' ? op.schedule : null;
    });
    const blank = blankSchedule('/w/app');
    const initial: Schedule = { ...blank, id: 's-spare', name: 'Backlog', run: { ...blank.run, to: 'thread', prompt: 'Work the backlog' }, runsOn: { kind: 'every' } };
    const board = fx.board({ lanes: [fx.lane({ id: '/w/app', path: '/w/app' })] });
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    await act(async () => {
      root.render(<ScheduleDialog schedule={initial} board={board} devices={null} now={fx.NOW} onClose={() => {}} onSaved={() => {}} />);
    });

    await act(async () => button(el, 'When', 'Spare usage')!.click());
    expect(button(el, 'Does', 'New session')!.getAttribute('aria-checked')).toBe('true');
    expect(button(el, 'Does', 'One session')).toBeUndefined();
    expect(button(el, 'Runs on', 'This machine')).toBeDefined();
    expect(button(el, 'Runs on', 'Every machine')).toBeUndefined();
    const left = el.querySelector<HTMLInputElement>('input[aria-label="How much of its limit is left, in percent"]')!;
    const before = el.querySelector<HTMLInputElement>('input[aria-label="How long before its limit resets"]')!;
    expect([left.value, before.value]).toEqual(['30', '8h']);
    const type = (input: HTMLInputElement, value: string) => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, value);
      input.dispatchEvent(new Event('input', { bubbles: true }));
    };
    await act(async () => type(left, '45'));
    await act(async () => type(before, '1d'));
    await act(async () => el.querySelector<HTMLButtonElement>('button[type="submit"]')!.click());

    const op = engine.sent('schedule_op').map((a) => a.op as ScheduleOp).at(-1)!;
    expect(op.op).toBe('save');
    if (op.op === 'save') {
      expect(op.schedule.when).toEqual({ kind: 'spare', left: 45, before: '1d' });
      expect(op.schedule.run.to).toBe('new');
      expect(op.schedule.runsOn).toEqual({ kind: 'one' });
    }
    await act(async () => root.unmount());
    el.remove();
  });

  it('isn’t offered for a bot’s schedule, which wakes the bot’s own session', async () => {
    engine.answer('schedule_times', { words: '', next: [] });
    const initial: Schedule = { ...blankSchedule('/w/app'), id: 's-bot', name: 'Wake', when: { kind: 'time', rule: 'weekdays 9:00' } };
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    await act(async () => {
      root.render(<ScheduleDialog schedule={initial} board={fx.board({})} devices={null} now={fx.NOW} onClose={() => {}} onSaved={() => {}} linked={{ name: 'Triage', save: async () => {} }} />);
    });
    expect(button(el, 'When', 'At times')).toBeDefined();
    expect(button(el, 'When', 'Spare usage')).toBeUndefined();
    await act(async () => root.unmount());
    el.remove();
  });
});
