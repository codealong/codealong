// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import { closeBotDialog, openBotDialog } from '../botDialog';
import { FIRST_RUN, JOBS } from '../botJobs';
import * as fx from '../testing/fixtures';
import type { Board } from '../types';
import { BotPageHost } from './MainDialogs';

const roots: Root[] = [];
afterEach(() => {
  act(() => { closeBotDialog(); closeBotDialog(); });
  for (const r of roots.splice(0)) act(() => r.unmount());
});

const click = (el: Element | null | undefined) => act(() => el?.dispatchEvent(new MouseEvent('click', { bubbles: true })));
const byText = (el: Element, selector: string, words: string) => [...el.querySelectorAll(selector)].find((x) => x.textContent?.includes(words));
const job = (id: string) => JOBS.find((j) => j.id === id)!;

function write(el: Element, text: string) {
  const of = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement : el.tagName === 'SELECT' ? HTMLSelectElement : HTMLInputElement;
  act(() => {
    Object.getOwnPropertyDescriptor(of.prototype, 'value')!.set!.call(el, text);
    el.dispatchEvent(new Event(el.tagName === 'SELECT' ? 'change' : 'input', { bubbles: true }));
  });
}

/** New bot's page as the window hosts it. */
async function page(board: Partial<Board> = {}) {
  engine.answer('get_config', () => new Promise(() => {}));
  engine.answer('bot_emoji', ['🛡️']);
  engine.answer('schedule_times', { words: 'Weekdays at 9:00', next: [fx.NOW] });
  engine.answer('bot_op', { id: 'b-new', slug: 'new' });
  // Kept a minute once read (startAccounts.ts), so the same for every test here.
  engine.answer('start_options', { accounts: ['atlas', 'kestrel'].map((name) => fx.startAccount({ name })), codexProjects: [], claudeModels: [] });
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  roots.push(root);
  const shown = vi.fn();
  const draw = (over: Partial<Board> = board) => act(() => root.render(<BotPageHost board={fx.board({ bots: [], ...over })} devices={null} now={fx.NOW} back="Sessions" report={{ error: () => {}, info: () => {} }} onShowSchedule={() => {}} onShowBot={shown} onShowSession={() => {}} />));
  draw();
  act(() => openBotDialog('new'));
  await settle();
  const box = () => el.querySelector<HTMLTextAreaElement>('textarea[aria-label="What it should take care of"]')!;
  const name = () => el.querySelector<HTMLInputElement>('.ca-botdlg-name')!;
  const make = () => [...el.querySelectorAll('button')].find((b) => b.textContent === 'Make bot')!;
  const often = () => el.querySelector<HTMLSelectElement>('select[aria-label="When it runs"]')!;
  const made = () => engine.sent('bot_op').map((a) => a.op as { op: string; bot: { name: string; prompt: string; folder: string; account: string; asksFirst?: boolean }; wakes: { rule: string }[]; first: string });
  return { el, shown, draw, box, name, make, often, made };
}

describe('New bot', () => {
  it('makes a working bot of a job in two presses, and shows it at work', async () => {
    const p = await page();
    expect(document.activeElement).toBe(p.box());
    expect(p.make().disabled).toBe(true);
    click(byText(p.el, '.ca-botnew-job', 'Morning brief'));
    expect([p.name().value, p.box().value, p.often().value]).toEqual(['Morning brief', job('brief').prompt, 'weekdays']);
    act(() => p.el.querySelector('form')!.requestSubmit());
    await settle();
    expect(p.made()).toMatchObject([{ op: 'make', bot: { name: 'Morning brief' }, wakes: [{ rule: 'weekdays 9:00' }], first: FIRST_RUN }]);
    expect(p.made()[0].bot.asksFirst, 'it goes by its account’s permissions').toBeFalsy();
    // Its conversation, once the board has it.
    expect(p.shown).not.toHaveBeenCalled();
    p.draw({ bots: [fx.bot({ id: 'b-new', name: 'Morning brief' })] });
    expect(p.shown).toHaveBeenCalledWith('b-new');
  });

  it('takes a job in your own words as you write it, which no press on a job loses', async () => {
    const p = await page();
    write(p.box(), 'Tell me when the Kestrel build breaks. ');
    expect(p.box().value, 'a space on its way to a word stays').toBe('Tell me when the Kestrel build breaks. ');
    expect([...p.el.querySelectorAll<HTMLButtonElement>('.ca-botnew-job')].every((b) => b.disabled)).toBe(true);
    // Woken by nobody but you until you say, which it says.
    expect(p.often().value).toBe('never');
    expect(p.el.textContent).toContain('It does nothing by itself');
    expect(p.make().disabled).toBe(true);
    write(p.name(), 'Build watch');
    expect(p.make().disabled).toBe(false);
    write(p.often(), 'hourly');
    act(() => p.el.querySelector('form')!.requestSubmit());
    await settle();
    expect(p.made()).toMatchObject([{ bot: { name: 'Build watch', prompt: 'Tell me when the Kestrel build breaks.' }, wakes: [{ rule: 'every 1h' }] }]);
  });

  it('keeps what you add to a job it was started from, its own card pressed again too', async () => {
    const p = await page();
    click(byText(p.el, '.ca-botnew-job', 'Watch a page'));
    write(p.box(), `${p.box().value}https://kestrel.example/pricing`);
    const picked = byText(p.el, '.ca-botnew-job', 'Watch a page') as HTMLButtonElement;
    expect([picked.disabled, picked.getAttribute('aria-pressed')]).toEqual([true, 'true']);
    act(() => picked.click());
    expect(p.box().value).toContain('https://kestrel.example/pricing');
  });

  it('keeps what you add to a watch’s instructions', async () => {
    engine.answer('bot_template', { ...fx.bot(), id: '', slug: '', name: 'Orchestrator', emoji: '🧭', prompt: 'Run a tick.', may: { send: false, start: false, wake: false } });
    const p = await page();
    click(byText(p.el, '.ca-botnew-job', 'Keep watch'));
    await settle();
    const card = () => byText(p.el, '.ca-botnew-job', 'Morning brief') as HTMLButtonElement;
    expect([p.box().value, card().disabled]).toEqual(['Run a tick.', false]);
    write(p.box(), 'Run a tick. Leave Kestrel alone.');
    expect(card().disabled).toBe(true);
    // Cleared, it's no watch any more, and may do what any new bot may.
    write(p.box(), '');
    expect(p.el.querySelector<HTMLSelectElement>('select[aria-label="What it keeps watch over"]')!.value).toBe('');
    write(p.box(), 'Tell me when the Kestrel build breaks.');
    act(() => p.el.querySelector('form')!.requestSubmit());
    await settle();
    expect(p.made()).toMatchObject([{ bot: { may: { send: true, start: true } }, wakes: [] }]);
    expect(engine.sent('schedule_op')).toEqual([]);
  });

  it('keeps where it works as you go from job to job, and drops what the last one filled in', async () => {
    const p = await page({ lanes: [fx.lane({ path: '/Users/me/projects/northwind-app', project: 'Northwind' })] });
    click(byText(p.el, '.ca-botnew-job', 'Weekly report'));
    expect(p.el.querySelector<HTMLSelectElement>('select[aria-label="On which day"]')!.value).toBe('fri');
    click(byText(p.el, '.ca-botnew-job', 'Watch a page'));
    expect([p.name().value, p.often().value]).toEqual(['Watch a page', 'daily']);
    expect(p.box().value.endsWith('The page: '), 'ready for the link').toBe(true);
  });

  it('starts a job that reads your mail on an account that can', async () => {
    const has = (account: string, ...names: string[]) => ({ account, servers: names.map((name) => ({ name, from: 'connector' })), asOf: fx.NOW });
    const p = await page({ mcp: [has('atlas', 'Figma'), has('kestrel', 'Gmail')] });
    click(byText(p.el, '.ca-botnew-job', 'Inbox triage'));
    expect(p.el.querySelector('.ca-botform-needs')?.textContent).toBe('Gmail, on kestrel');
    act(() => p.el.querySelector('form')!.requestSubmit());
    await settle();
    expect(p.made()[0].bot.account).toBe('kestrel');
    // Another job in its place leaves that account to Auto again.
    act(() => openBotDialog('new'));
    await settle();
    click(byText(p.el, '.ca-botnew-job', 'Inbox triage'));
    click(byText(p.el, '.ca-botnew-job', 'Morning brief'));
    act(() => p.el.querySelector('form')!.requestSubmit());
    await settle();
    expect(p.made()[1].bot).toMatchObject({ name: 'Morning brief', account: '' });
    // Cleared for a job of your own, neither the account nor the mail comes back with it.
    act(() => openBotDialog('new'));
    await settle();
    click(byText(p.el, '.ca-botnew-job', 'Inbox triage'));
    write(p.box(), '');
    write(p.box(), 'Tell me when the Kestrel build breaks.');
    expect(p.el.querySelector('.ca-botform-needs, .ca-botnew-job.is-on')).toBeNull();
    act(() => p.el.querySelector('form')!.requestSubmit());
    await settle();
    expect(p.made()[2].bot.account).toBe('');
    // With none that can, it says so, and makes it all the same.
    act(() => openBotDialog('new'));
    p.draw({ mcp: [has('atlas', 'Figma')] });
    await settle();
    click(byText(p.el, '.ca-botnew-job', 'Inbox triage'));
    expect(p.el.querySelector('.ca-botform-needs.is-missing')?.textContent).toContain('None of your accounts can read your mail yet');
    expect(p.make().disabled).toBe(false);
  });

  it('has the rest of its settings put away under All settings', async () => {
    const p = await page();
    const all = p.el.querySelector<HTMLDetailsElement>('details.ca-botform-all')!;
    expect(all.open).toBe(false);
    expect(all.querySelector('.ca-botdlg-takes')).not.toBeNull();
    expect(all.querySelector('.ca-botdlg-handle')).not.toBeNull();
  });

  it('isn’t shown once you’ve gone on to another bot’s page', async () => {
    const other = fx.bot({ id: 'b-rel', slug: 'release', name: 'Release captain' });
    const p = await page({ bots: [other] });
    click(byText(p.el, '.ca-botnew-job', 'Morning brief'));
    act(() => p.el.querySelector('form')!.requestSubmit());
    await settle();
    engine.answer('file_text', () => new Promise(() => {}));
    act(() => openBotDialog(other));
    await settle();
    p.draw({ bots: [other, fx.bot({ id: 'b-new', name: 'Morning brief' })] });
    expect(p.shown).not.toHaveBeenCalled();
  });
});
