// @vitest-environment jsdom
import { engine, press, settle } from '../testing/dom';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { closeBotDialog, openBotDialog } from '../botDialog';
import { setBotArchived } from '../bots';
import { board, deviceView, devicesView, lane, startAccount } from '../testing/fixtures';
import type { Bot, BotItem, Schedule } from '../types';
import { BotPageHost } from './MainDialogs';

const ID = '@k3str3l001:b-1';

/** The bot as its home machine has it, and as its card there shows it here. */
const home: Bot = {
  id: ID,
  slug: 'patrol',
  name: 'Patrol',
  emoji: '🔎',
  prompt: 'Keep watch over the deploys.',
  folder: '/Users/me/projects/northwind-app',
  account: 'atlas',
  freshAfter: '1d',
  paused: false,
  may: { send: true, start: true, wake: false },
  createdAt: 10,
  updatedAt: 40,
};
const card: BotItem = { id: ID, slug: 'patrol', name: 'Patrol', emoji: '🔎', prompt: '', folder: '', account: '', freshAfter: '', paused: false, may: { send: true, start: true, wake: false }, createdAt: 0, updatedAt: 0, n: 2, waiting: 0, triggers: [], past: [], runs: [], notes: '' };
const wake: Schedule = {
  id: 's-wake',
  name: 'Weekday sweep',
  when: { kind: 'time', rule: 'weekdays at 9am' },
  run: { to: 'bot', bot: 'b-1', prompt: 'Look for new advisories.', folder: '' },
  onlyIf: '',
  paused: false,
  updatedAt: 120,
  createdAt: 10,
  catchUp: true,
  notes: true,
  once: false,
} as unknown as Schedule;

const devices = devicesView({
  devices: [deviceView({ short: 'k3str3l001', key: 'k3str3l001', name: 'Kestrel', online: true, remoteControl: true, delegation: true })],
  lanes: [lane({ id: '@k3str3l001:/Users/me/projects/northwind-app', path: '/Users/me/projects/northwind-app', project: 'Northwind', callsign: 'northwind-app', device: { short: 'k3str3l001', name: 'Kestrel', color: 'blue', online: true, lastSeen: null } })],
});

let cleanup: (() => void) | null = null;
/** What a local bot's Its work showed in Schedules: a linked bot's opens there instead. */
let shown: string[] = [];
// Its face asks the settings who draws, here: no one.
beforeEach(() => engine.answer('get_config', { config: { accounts: [], emblems: { account: '' } } }));
afterEach(() => {
  shown = [];
  cleanup?.();
  cleanup = null;
  act(() => closeBotDialog());
});

function mount() {
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  act(() => root.render(<BotPageHost board={board()} devices={devices} now={Date.now()} back="Sessions" report={{ error: () => {}, info: () => {} }} onShowSchedule={(id) => shown.push(id)} onShowBot={() => {}} onShowSession={() => {}} />));
  cleanup = () => act(() => root.unmount());
  return host;
}

function type(field: HTMLInputElement | HTMLTextAreaElement, value: string) {
  const proto = field instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  act(() => {
    Object.getOwnPropertyDescriptor(proto, 'value')!.set!.call(field, value);
    field.dispatchEvent(new Event('input', { bubbles: true }));
  });
}

const button = (host: HTMLElement, text: string) => [...host.querySelectorAll('button')].find((b) => b.textContent?.trim() === text);

describe('a bot on another machine', () => {
  it('opens Bot settings as its machine has it, and Save sends the change there', async () => {
    engine.answer('bot_settings', ({ save }: Record<string, unknown>) => (save ? { ...(save as Bot), updatedAt: 50 } : home));
    engine.answer('device_start_options', { accounts: [startAccount({ name: 'atlas' })], groups: [], codexProjects: [], claudeModels: [] });
    act(() => openBotDialog(card));
    const host = mount();
    await settle();
    await settle();

    expect(host.querySelector('.ca-dialog-head h2')?.textContent).toBe('Bot settings');
    expect(host.querySelector('.ca-dialog-lede')?.textContent).toContain('Lives on Kestrel');
    const name = host.querySelector<HTMLInputElement>('input[aria-label="Its name"]')!;
    expect(name.value).toBe('Patrol');
    expect(host.querySelector<HTMLTextAreaElement>('textarea')?.value).toBe('Keep watch over the deploys.');
    // Who it is and a move stay on its machine.
    expect(host.querySelector<HTMLInputElement>(`input[aria-label="What it's named by in a command or a message"]`)?.readOnly).toBe(true);
    expect(host.querySelector('select[aria-label="Home machine"]')).toBeNull();
    expect(host.querySelector('select[aria-label="What it keeps watch over"]')).toBeNull();
    // Its helpers are placed as its machine says: there by default, or here.
    const helpers = host.querySelector<HTMLSelectElement>('select[aria-label="Where helpers run"]')!;
    expect([...helpers.options].map((o) => o.textContent)).toEqual(['Helpers on Kestrel', 'Helpers on any available machine', 'Helpers on MacBook Pro']);

    type(name, 'Lookout');
    act(() => button(host, 'Save')!.click());
    await settle();

    const asked = engine.sent('bot_settings');
    expect(asked).toHaveLength(2);
    expect(asked[0]).toEqual({ bot: ID, save: null });
    expect(asked[1].bot).toBe(ID);
    expect(asked[1].save).toMatchObject({ name: 'Lookout', slug: 'patrol', prompt: 'Keep watch over the deploys.', updatedAt: 40 });
    expect(engine.sent('bot_op')).toHaveLength(0);
    expect(host.querySelector('[role="dialog"]')).toBeNull();
  });

  it('opens a schedule that wakes it over the settings, which stay as they were', async () => {
    engine.answer('bot_settings', home);
    engine.answer('device_start_options', { accounts: [], groups: [], codexProjects: [], claudeModels: [] });
    engine.answer('bot_schedules', ({ save }: Record<string, unknown>) => [save ?? wake]);
    act(() => openBotDialog(card));
    const host = mount();
    await settle();
    await settle();
    type(host.querySelector<HTMLInputElement>('input[aria-label="Its name"]')!, 'Lookout');
    act(() => host.querySelector<HTMLButtonElement>('#ca-botdlg-work-tab')!.click());
    await settle();

    expect(host.querySelector('[aria-label="Schedules that wake it"]')?.textContent).toContain('These run on Kestrel');
    const listed = host.querySelector<HTMLButtonElement>('.ca-botface-trigger')!;
    expect(listed.textContent).toBe('Weekday sweepweekdays at 9am');
    act(() => listed.click());
    await settle();
    // Over the page, which stays under it.
    const over = host.querySelector<HTMLElement>('.ca-scrim')!;
    expect(over.querySelector('[aria-label="What it asks of the bot"]')).not.toBeNull();
    act(() => button(over, 'Save')!.click());
    await settle();
    await settle();

    expect(shown).toEqual([]);
    expect(engine.sent('bot_schedules').filter((a) => a.save)).toEqual([{ bot: ID, save: expect.objectContaining({ id: 's-wake', updatedAt: 120 }) }]);
    // Back on Its work, with what was typed in its settings still there.
    expect(host.querySelector('#ca-botdlg-work-tab')?.getAttribute('aria-selected')).toBe('true');
    act(() => host.querySelector<HTMLButtonElement>('#ca-botdlg-settings-tab')!.click());
    expect(host.querySelector<HTMLInputElement>('input[aria-label="Its name"]')?.value).toBe('Lookout');
    expect(engine.sent('bot_settings').filter((a) => a.save)).toHaveLength(0);
  });

  it('shows its notes as its machine has them, to read, with no file here to open', async () => {
    engine.answer('bot_settings', home);
    engine.answer('device_start_options', { accounts: [], groups: [], codexProjects: [], claudeModels: [] });
    engine.answer('bot_notes', { text: '## Open\n\n- The staging deploy is stuck', clipped: false, at: Date.now() - 2 * 3600e3 });
    act(() => openBotDialog(card));
    const host = mount();
    await settle();
    await settle();
    expect(engine.sent('bot_notes')).toEqual([]);
    act(() => host.querySelector<HTMLButtonElement>('#ca-botdlg-notes-tab')!.click());
    await settle();

    expect(engine.sent('bot_notes')).toEqual([{ bot: ID }]);
    const notes = host.querySelector<HTMLElement>('.ca-botnotes')!;
    expect(notes.querySelector('.ca-botnotes-head')?.textContent).toBe('Written 2h ago on Kestrel');
    expect(notes.querySelector('li')?.textContent).toBe('The staging deploy is stuck');
    expect(button(notes, 'Show in Finder')).toBeUndefined();
    expect(engine.sent('file_text')).toEqual([]);
  });

  it('says why its notes can’t be read, and tries again', async () => {
    engine.answer('bot_settings', home);
    engine.answer('device_start_options', { accounts: [], groups: [], codexProjects: [], claudeModels: [] });
    let updated = false;
    engine.answer('bot_notes', () => {
      if (!updated) throw 'Update Codealong on Kestrel to read its bots’ notes from here.';
      return { text: 'All quiet.', clipped: false, at: Date.now() };
    });
    act(() => openBotDialog(card));
    const host = mount();
    await settle();
    await settle();
    act(() => host.querySelector<HTMLButtonElement>('#ca-botdlg-notes-tab')!.click());
    await settle();
    const notes = host.querySelector<HTMLElement>('.ca-botnotes')!;
    expect(notes.querySelector('[role="alert"]')?.textContent).toBe('Update Codealong on Kestrel to read its bots’ notes from here.');
    updated = true;
    act(() => button(notes, 'Try again')!.click());
    await settle();
    expect(notes.querySelector('[role="alert"]')).toBeNull();
    expect(notes.querySelector('.ca-botnotes-doc')?.textContent).toBe('All quiet.');
  });

  it('shows a schedule as it was saved, and edits it again from there', async () => {
    engine.answer('bot_settings', home);
    engine.answer('device_start_options', { accounts: [], groups: [], codexProjects: [], claudeModels: [] });
    // Its machine stamps each save, and refuses one of what it has changed since.
    let there = wake;
    engine.answer('bot_schedules', ({ save }: Record<string, unknown>) => {
      const next = save as Schedule | null;
      if (next) {
        if (next.updatedAt !== there.updatedAt) throw 'It changed since you opened it.';
        there = { ...next, updatedAt: there.updatedAt + 1 };
      }
      return [there];
    });
    act(() => openBotDialog(card));
    const host = mount();
    await settle();
    await settle();
    act(() => host.querySelector<HTMLButtonElement>('#ca-botdlg-work-tab')!.click());
    await settle();
    for (const name of ['Morning sweep', 'Evening sweep']) {
      act(() => host.querySelector<HTMLButtonElement>('.ca-botface-trigger')!.click());
      await settle();
      const over = host.querySelector<HTMLElement>('.ca-scrim')!;
      type(over.querySelector<HTMLInputElement>('input')!, name);
      act(() => button(over, 'Save')!.click());
      await settle();
      await settle();
      expect(host.querySelector('.ca-scrim')).toBeNull();
      expect(host.querySelector('.ca-botface-trigger')!.textContent).toContain(name);
    }
    expect(there).toMatchObject({ name: 'Evening sweep', updatedAt: 122 });
  });

  it('never asks this machine to pick its emoji, as it opens or as its picker does, and takes one typed here', async () => {
    engine.answer('bot_settings', ({ save }: Record<string, unknown>) => (save ? { ...(save as Bot), updatedAt: 50 } : { ...home, emoji: '' }));
    engine.answer('device_start_options', { accounts: [], groups: [], codexProjects: [], claudeModels: [] });
    act(() => openBotDialog({ ...card, emoji: '' }));
    const host = mount();
    await settle();
    await settle();
    // Past the moment a bot here with no emoji is picked one for its name.
    await act(() => new Promise((resolve) => setTimeout(resolve, 800)));
    act(() => host.querySelector<HTMLButtonElement>('button[aria-label="Its face"]')!.click());
    await settle();

    expect(engine.sent('bot_emoji')).toHaveLength(0);
    expect(host.querySelector('button[aria-label="Pick again"]')).toBeNull();
    expect(host.querySelector('.ca-facepick-note')?.textContent).toContain('picked on its home machine');
    type(host.querySelector<HTMLInputElement>('input[aria-label="An emoji of your own"]')!, '🦉');
    act(() => button(host, 'Save')!.click());
    await settle();
    expect(engine.sent('bot_settings').find((a) => a.save)?.save).toMatchObject({ emoji: '🦉' });
    expect(engine.sent('bot_emoji')).toHaveLength(0);
  });

  it('is deleted on its machine, with the schedules that wake it there, once they’re read', async () => {
    engine.answer('bot_settings', home);
    engine.answer('device_start_options', { accounts: [], groups: [], codexProjects: [], claudeModels: [] });
    let read: (wakes: Schedule[]) => void = () => {};
    engine.answer('bot_schedules', () => new Promise((r) => { read = r as typeof read; }));
    engine.answer('bot_op', { removed: ID });
    act(() => openBotDialog(card));
    const host = mount();
    await settle();
    await settle();
    act(() => button(host, 'Delete bot…')!.click());
    await settle();
    const over = () => host.querySelector<HTMLElement>('.ca-scrim')!;
    expect(button(over(), 'Delete bot')!.disabled).toBe(true);
    await act(async () => read([wake]));
    await settle();
    expect(over().textContent).toContain('It’s deleted on Kestrel');
    expect(over().textContent).toContain('“Weekday sweep”');
    act(() => button(over(), 'Delete bot')!.click());
    await settle();
    expect(engine.sent('bot_op').at(-1)).toMatchObject({ op: { op: 'remove', id: ID, with_schedules: true, shown: ['s-wake'] } });
    expect(host.querySelector('[role="dialog"]')).toBeNull();
  });

  it('is archived there with no Undo, which only its machine could do', async () => {
    engine.answer('bot_op', { removed: ID });
    const report = { info: vi.fn(), error: vi.fn(), undo: vi.fn() };
    await setBotArchived(card, true, report);
    expect(engine.sent('bot_op').at(-1)).toMatchObject({ op: { op: 'archive', id: ID, archived: true } });
    expect(report.info).toHaveBeenCalledWith('Archived Patrol.');
    expect(report.undo).not.toHaveBeenCalled();
    await setBotArchived({ ...card, id: 'b-1' }, true, report);
    expect(report.undo).toHaveBeenCalledTimes(1);
  });

  it('finds a schedule on Return, and doesn’t save the bot', async () => {
    engine.answer('bot_settings', home);
    engine.answer('device_start_options', { accounts: [], groups: [], codexProjects: [], claudeModels: [] });
    engine.answer('bot_schedules', [wake]);
    act(() => openBotDialog(card));
    const host = mount();
    await settle();
    await settle();
    act(() => host.querySelector<HTMLButtonElement>('#ca-botdlg-work-tab')!.click());
    await settle();
    const find = host.querySelector<HTMLInputElement>('input[aria-label="Find schedule"]')!;
    act(() => find.focus());
    type(find, 'sweep');
    // The list is inside Bot settings' form, where Return would save it.
    expect(press('Enter').defaultPrevented).toBe(true);
    await settle();
    expect(engine.sent('bot_settings').filter((a) => a.save)).toHaveLength(0);
    expect(host.querySelector('[role="dialog"]')).not.toBeNull();
  });

  it('on a machine from before, says to update it there and still lists the schedules', async () => {
    engine.answer('bot_settings', () => {
      throw 'Update Codealong on Kestrel to change this bot from here.';
    });
    engine.answer('bot_schedules', [wake]);
    act(() => openBotDialog(card));
    const host = mount();
    await settle();
    await settle();

    expect(host.querySelector('[role="alert"]')?.textContent).toBe('Update Codealong on Kestrel to change this bot from here.');
    expect(host.querySelector('input[aria-label="Its name"]')).toBeNull();
    const listed = host.querySelector<HTMLButtonElement>('.ca-botface-trigger')!;
    expect(listed.textContent).toContain('Weekday sweep');
    act(() => listed.click());
    await settle();
    expect(host.querySelector('[aria-label="What it asks of the bot"]')).not.toBeNull();
  });
});
