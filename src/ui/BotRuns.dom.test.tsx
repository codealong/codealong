// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import { EACH_RUN } from '../botJobs';
import { blankSchedule } from '../schedules';
import * as fx from '../testing/fixtures';
import type { BotItem, ScheduleItem, ScheduleOp } from '../types';
import { BotDialog } from './BotDialog';

const roots: Root[] = [];
afterEach(() => {
  for (const r of roots.splice(0)) act(() => r.unmount());
});

const click = (el: Element | null | undefined) => act(() => el?.dispatchEvent(new MouseEvent('click', { bubbles: true })));
const byText = (el: Element, selector: string, words: string) => [...el.querySelectorAll(selector)].find((x) => x.textContent?.includes(words));

function write(el: Element, text: string) {
  const of = el.tagName === 'SELECT' ? HTMLSelectElement : HTMLInputElement;
  act(() => {
    Object.getOwnPropertyDescriptor(of.prototype, 'value')!.set!.call(el, text);
    el.dispatchEvent(new Event(el.tagName === 'SELECT' ? 'change' : 'input', { bubbles: true }));
  });
}

const wakes = (id: string, over: Partial<ScheduleItem> = {}): ScheduleItem => ({ ...blankSchedule(''), id, name: id, whenWords: 'Weekdays at 9:00', runs: [], asked: 0, onlyIf: 'gh pr list', run: { ...blankSchedule('').run, to: 'bot', bot: 'b-ops', prompt: 'Check the deploys.' }, ...over });

/** Bot settings on a bot these schedules wake. */
async function settings(schedules: ScheduleItem[], over: Partial<BotItem> = {}) {
  engine.answer('file_text', () => new Promise(() => {}));
  engine.answer('get_config', () => new Promise(() => {}));
  engine.answer('schedule_times', { words: '', next: [fx.NOW] });
  engine.answer('bot_op', { id: 'b-ops', slug: 'ops' });
  engine.answer('schedule_op', { id: 's' });
  const bot = fx.bot({ id: 'b-ops', name: 'Ops', emoji: '🛠️', triggers: schedules.map((s) => s.id), ...over });
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  roots.push(root);
  const shown = vi.fn();
  act(() => root.render(<BotDialog page={{ back: 'Sessions' }} bot={bot} board={fx.board({ schedules, bots: [bot] })} now={fx.NOW} onShowSchedule={shown} />));
  await settle();
  const often = () => el.querySelector<HTMLSelectElement>('select[aria-label="When it runs"]');
  const save = async () => {
    act(() => el.querySelector('form')!.requestSubmit());
    await settle();
  };
  const asked = () => engine.sent('schedule_op').map((a) => a.op as ScheduleOp);
  return { el, shown, often, save, asked };
}

describe('when a bot there is runs, on its card', () => {
  it('is its one schedule’s times, whose change keeps the rest of it', async () => {
    const p = await settings([wakes('s-1', { when: { kind: 'time', rule: 'weekdays 9:00' } })]);
    expect(p.often()!.value).toBe('weekdays');
    write(p.el.querySelector('input[type="time"]')!, '07:30');
    await p.save();
    expect(p.asked()).toMatchObject([{ op: 'save', schedule: { id: 's-1', when: { kind: 'time', rule: 'weekdays 7:30' }, onlyIf: 'gh pr list', run: { bot: 'b-ops', prompt: 'Check the deploys.' } } }]);
  });

  it('leaves its schedule alone when only its settings change, however its time is written', async () => {
    for (const rule of ['Weekdays 09:00', 'mon,thu 10:30']) {
      const p = await settings([wakes('s-1', { when: { kind: 'time', rule } })]);
      write(p.el.querySelector('.ca-botdlg-name')!, 'Operations');
      await p.save();
      expect(engine.sent('bot_op').at(-1)).toMatchObject({ op: { op: 'save', bot: { name: 'Operations' } } });
      expect(p.asked(), rule).toEqual([]);
    }
  });

  it('gives a bot nothing wakes its first schedule, named for it where that’s free', async () => {
    const other = wakes('Ops', { run: { ...blankSchedule('').run, to: 'new' } });
    const p = await settings([other], { triggers: [] });
    expect(p.often()!.value).toBe('never');
    write(p.often()!, 'daily');
    await p.save();
    expect(p.asked()).toMatchObject([{ op: 'save', schedule: { id: '', name: 'Ops 2', when: { rule: 'daily 9:00' }, run: { to: 'bot', bot: 'b-ops', prompt: EACH_RUN } } }]);
  });

  it('pauses its schedule rather than remove it, and has it run again as it was', async () => {
    const p = await settings([wakes('s-1')]);
    write(p.often()!, 'never');
    await p.save();
    expect(p.asked()).toEqual([{ op: 'pause', id: 's-1', paused: true }]);
    const again = await settings([wakes('s-1', { paused: true, when: { kind: 'time', rule: 'fri 16:00' } })]);
    expect(again.often()!.value).toBe('never');
    write(again.often()!, 'weekly');
    await again.save();
    expect(again.asked().at(-1)).toMatchObject({ op: 'save', schedule: { id: 's-1', paused: false, when: { rule: 'fri 16:00' }, run: { prompt: 'Check the deploys.' } } });
  });

  it('lists several, or one that isn’t at set times, each a click from Schedules', async () => {
    const many = await settings([wakes('s-1'), wakes('s-2'), wakes('s-old', { finished: fx.NOW - 1 })]);
    expect(many.often()).toBeNull();
    const rows = [...many.el.querySelectorAll('.ca-botform .ca-botface-trigger')];
    expect(rows.map((r) => r.querySelector('.ca-sessinsp-kin-title')?.textContent)).toEqual(['s-1', 's-2']);
    click(rows[1]);
    expect(many.shown).toHaveBeenCalledWith('s-2');
    const watch = await settings([wakes('s-3', { when: { kind: 'watch', command: 'gh api x', every: '5m', mode: 'lines' } })]);
    expect(watch.often()).toBeNull();
    expect(watch.el.querySelectorAll('.ca-botform .ca-botface-trigger')).toHaveLength(1);
  });

  it('leaves a follow-up that runs once as it is, listed under its times', async () => {
    const once = wakes('s-once', { once: true, whenWords: 'Every 5 minutes, once', when: { kind: 'time', rule: 'every 5m' } });
    const dated = wakes('s-dated', { when: { kind: 'time', rule: 'once 2027-01-04 15:00' } });
    const alone = await settings([once, dated]);
    expect(alone.often()!.value, 'neither is when it runs').toBe('never');
    expect(alone.el.querySelectorAll('.ca-botform .ca-botface-trigger')).toHaveLength(2);
    write(alone.often()!, 'weekdays');
    await alone.save();
    expect(alone.asked()).toMatchObject([{ op: 'save', schedule: { id: '', once: false, onlyIf: '', when: { rule: 'weekdays 9:00' }, run: { prompt: EACH_RUN } } }]);
    // Beside a schedule that goes on, whose times are still the card's.
    const both = await settings([once, wakes('s-1', { when: { kind: 'time', rule: 'fri 16:00' } })]);
    expect(both.often()!.value).toBe('weekly');
    write(both.often()!, 'never');
    await both.save();
    expect(both.asked().slice(1)).toEqual([{ op: 'pause', id: 's-1', paused: true }]);
  });

  it('says a first schedule would be skipped while the bot’s are paused, before it’s saved', async () => {
    const p = await settings([], { paused: true });
    expect(p.el.querySelector('.ca-botform')?.textContent).not.toContain('Its schedules are paused.');
    write(p.often()!, 'daily');
    expect(p.el.querySelector('.ca-botform')?.textContent).toContain('Its schedules are paused.');
  });

  it('counts as a change to lose, and says when all its schedules are paused', async () => {
    const p = await settings([wakes('s-1')], { paused: true });
    expect(p.el.querySelector('.ca-botform')?.textContent).toContain('Its schedules are paused.');
    click(byText(p.el, '.ca-botform button', 'Resume'));
    expect(p.el.querySelector('.ca-botform')?.textContent).not.toContain('Its schedules are paused.');
    write(p.often()!, 'daily');
    click(byText(p.el, '.ca-botform button', 'Open in Schedules'));
    expect(p.shown).not.toHaveBeenCalled();
    expect(p.el.querySelector('.ca-form-error')?.textContent).toContain('Save or cancel');
  });
});
