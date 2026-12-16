// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import type { ReactNode } from 'react';
import { blankSchedule } from '../schedules';
import * as fx from '../testing/fixtures';
import type { ScheduleItem } from '../types';
import { BotDialog } from './BotDialog';

function render(node: ReactNode) {
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(node));
  return el;
}

const click = (el: Element | null | undefined) => act(() => el?.dispatchEvent(new MouseEvent('click', { bubbles: true })));
const byText = (el: Element, selector: string, words: string) => [...el.querySelectorAll(selector)].find((x) => x.textContent?.includes(words));

// Two schedules wake it: one that goes on, one that ran once and is finished.
const wakes = (id: string, name: string, over: Partial<ScheduleItem> = {}): ScheduleItem => ({ ...blankSchedule(''), id, name, whenWords: 'Weekdays at 9:00', runs: [], asked: 0, run: { ...blankSchedule('').run, to: 'bot', bot: 'b-ops' }, ...over });
const schedules = [wakes('s-once', 'Check the deploy', { finished: fx.NOW - 1000, once: true }), wakes('s-perf', 'Performance triage')];
const bot = fx.bot({ id: 'b-ops', name: 'Ops', triggers: ['s-once', 's-perf'] });

/** Bot settings on `b`, and what the window was asked to show. */
async function settings(b = bot) {
  // Its notes and the settings that say who draws faces, which this doesn't need, stay unread.
  engine.answer('read_markdown', () => new Promise(() => {}));
  engine.answer('get_config', () => new Promise(() => {}));
  // An emoji for one that has none, picked for it as it opens (BotFacePicker.tsx `useBotFace`).
  engine.answer('bot_emoji', ['🛡️']);
  const shown = vi.fn();
  const el = render(<BotDialog bot={b} board={fx.board({ schedules, bots: [b], projects: [{ name: 'Northwind', lanes: 1, repos: [] }] })} now={fx.NOW} onShowSchedule={shown} />);
  await settle();
  return { el, shown };
}

/** Bot settings on Its work. */
async function itsWork(b = bot) {
  const got = await settings(b);
  click(byText(got.el, '[role="tab"]', 'Its work'));
  return got;
}

const pickIn = (el: Element, label: string, value: string) =>
  act(() => {
    const select = el.querySelector<HTMLSelectElement>(`select[aria-label="${label}"]`)!;
    Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value')!.set!.call(select, value);
    select.dispatchEvent(new Event('change', { bubbles: true }));
  });

describe('Bot settings’ Its work', () => {
  it('lists the schedules that wake it, the finished last, each a click from Schedules', async () => {
    const { el, shown } = await itsWork();
    const rows = [...el.querySelectorAll('.ca-botface-trigger')];
    expect(rows.map((r) => r.querySelector('.ca-sessinsp-kin-title')?.textContent)).toEqual(['Performance triage', 'Check the deploy']);
    expect(rows[1].textContent).toContain('Finished');
    click(rows[0]);
    expect(shown).toHaveBeenCalledWith('s-perf');
  });

  it('keeps what you changed, asking you to save it first', async () => {
    const { el, shown } = await itsWork();
    // Pause its schedules (unsaved), then pick one.
    click(byText(el, 'button', 'Pause its schedules'));
    click(el.querySelector('.ca-botface-trigger'));
    expect(shown).not.toHaveBeenCalled();
    expect(el.querySelector('.ca-form-error')?.textContent).toContain('Save or cancel');
  });

  it('counts what it keeps watch over, which isn’t among its settings, as a change', async () => {
    const { el, shown } = await settings();
    pickIn(el, 'What it keeps watch over', 'Northwind');
    click(byText(el, '[role="tab"]', 'Its work'));
    click(el.querySelector('.ca-botface-trigger'));
    expect(shown).not.toHaveBeenCalled();
    expect(el.querySelector('.ca-form-error')?.textContent).toContain('Save or cancel');
  });

  it('doesn’t count the emoji picked for one with none as you open it', async () => {
    const bare = fx.bot({ id: 'b-ops', name: 'Ops', triggers: ['s-once', 's-perf'], emoji: undefined });
    const { el, shown } = await settings(bare);
    // The picker asks once the name has stood still a moment, and wears what it's answered.
    await act(() => new Promise((r) => setTimeout(r, 900)));
    await settle();
    expect(engine.sent('bot_emoji').length).toBeGreaterThan(0);
    click(byText(el, '[role="tab"]', 'Its work'));
    click(el.querySelector('.ca-botface-trigger'));
    expect(shown).toHaveBeenCalledWith('s-perf');
  });
});
