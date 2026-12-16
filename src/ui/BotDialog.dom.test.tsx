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
const board = fx.board({ schedules, bots: [bot] });

/** Bot settings on Its work, and what the window was asked to show. */
async function itsWork() {
  // Its notes and the settings that say who draws faces, which this doesn't need, stay unread.
  engine.answer('read_markdown', () => new Promise(() => {}));
  engine.answer('get_config', () => new Promise(() => {}));
  const shown = vi.fn();
  const el = render(<BotDialog bot={bot} board={board} now={fx.NOW} onShowSchedule={shown} />);
  await settle();
  click(byText(el, '[role="tab"]', 'Its work'));
  return { el, shown };
}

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
});
