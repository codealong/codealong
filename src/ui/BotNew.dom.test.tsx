// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { Profiler } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { closeBotDialog, openBotDialog } from '../botDialog';
import { FIRST_RUN, JOBS } from '../botJobs';
import * as fx from '../testing/fixtures';
import type { Board, BotDraft, BotDraftAsk, Question } from '../types';
import { BotPageHost } from './MainDialogs';

// jsdom lays nothing out, so it has no scrolling.
Element.prototype.scrollIntoView ??= () => {};

const roots: Root[] = [];
/** Called each time React has put a change on the page, before any effect of it runs: what a slow
 *  machine can show, and take a key press in. */
let onCommit = () => {};
afterEach(() => {
  onCommit = () => {};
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

/** New bot's page as the window hosts it, the settings read as `config` says: never, unless it does. */
async function page(board: Partial<Board> = {}, config: unknown = () => new Promise(() => {})) {
  engine.answer('get_config', config);
  engine.answer('bot_emoji', ['🛡️']);
  engine.answer('schedule_times', { words: 'Weekdays at 9:00', next: [fx.NOW] });
  engine.answer('bot_op', { id: 'b-new', slug: 'new' });
  // Kept a minute once read (startAccounts.ts), so the same for every test here.
  // Only what's in Sealed goes by a group of its own.
  engine.answer('start_options', { projectDefaults: { Sealed: 'northwind' }, accounts: ['atlas', 'kestrel'].map((name) => fx.startAccount({ name, places: [{ place: 'codealong', label: 'Codealong' }] })), codexProjects: [], claudeModels: [] });
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  roots.push(root);
  const shown = vi.fn();
  const draw = (over: Partial<Board> = board) => act(() => root.render(<Profiler id="page" onRender={() => onCommit()}><BotPageHost board={fx.board({ bots: [], ...over })} devices={null} now={fx.NOW} back="Sessions" report={{ error: () => {}, info: () => {} }} onShowSchedule={() => {}} onShowBot={shown} onShowSession={() => {}} /></Profiler>));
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
    expect(p.el.querySelector('.ca-botform-needs.is-missing')?.textContent).toContain('Your mail isn’t connected to any of your accounts yet');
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

describe('the rest worked out from your words', () => {
  const DRAFT: BotDraft = { name: 'Atlas updates', emoji: '🚢', instructions: 'Write up what shipped in Atlas and post it to #updates.', when: 'thu 16:00', project: 'Atlas', uses: ['Slack'], questions: [] };
  const ASKS: Question = { question: 'Who reads it?', header: 'Readers', options: [{ label: 'The team', recommended: true }, { label: 'Customers' }] };
  const WORDS = 'every thursday at 4 write up what shipped in atlas and post it';
  const atlas = fx.lane({ path: '/Users/me/projects/atlas', project: 'Atlas', origin: 'main' });
  const mcp = [{ account: 'atlas', servers: [], asOf: fx.NOW }, { account: 'kestrel', servers: [{ name: 'Slack', from: 'connector' }], asOf: fx.NOW }];
  // Its Auto starts everything in a boundary Slack is outside.
  const sealed = fx.lane({ id: 's', path: '/Users/me/projects/sealed', project: 'Sealed', origin: 'main' });
  const bounded = { config: { boundaries: [{ name: 'northwind', accounts: ['atlas'], require_commercial: false }], routing: { groups: [{ name: 'northwind', strategy: 'usage', members: [{ account: 'atlas' }] }] }, accounts: [], emblems: { account: '' } } };
  const fillIn = (el: Element) => byText(el, 'button', 'Fill in the rest') as HTMLButtonElement | undefined;
  const asked = () => engine.sent('draft_bot').map((a) => a.ask as BotDraftAsk);

  it('fills in all of it, to change or go back from, and makes nothing', async () => {
    const p = await page({ lanes: [atlas], mcp });
    expect(fillIn(p.el), 'nothing to work out yet').toBeUndefined();
    engine.answer('draft_bot', DRAFT);
    write(p.box(), WORDS);
    click(fillIn(p.el));
    await settle();
    expect(asked()).toEqual([{ words: WORDS, answers: [], account: '', folder: '', lent: false }]);
    expect([p.name().value, p.box().value, p.often().value]).toEqual(['Atlas updates', DRAFT.instructions, 'weekly']);
    expect(p.el.querySelector('.ca-botdlg-face')?.textContent).toContain('🚢');
    expect(p.el.querySelector('.ca-botform-needs')?.textContent).toBe('Slack, on kestrel');
    expect(p.made()).toEqual([]);
    click(byText(p.el, 'button', 'Back to your words'));
    expect([p.name().value, p.box().value, p.often().value]).toEqual(['', WORDS, 'never']);
    expect(p.el.querySelector('.ca-botform-needs')).toBeNull();
    click(fillIn(p.el));
    await settle();
    act(() => p.el.querySelector('form')!.requestSubmit());
    await settle();
    expect(p.made()).toMatchObject([{ bot: { name: 'Atlas updates', prompt: DRAFT.instructions, folder: atlas.path, account: 'kestrel' }, wakes: [{ rule: 'thu 16:00' }] }]);
  });

  it('shows its instructions as its name and face come, never those over the words you wrote', async () => {
    const p = await page({ lanes: [atlas], mcp });
    engine.answer('draft_bot', DRAFT);
    write(p.box(), WORDS);
    const seen = new Set<string>();
    onCommit = () => seen.add([p.name().value, p.el.querySelector('.ca-botdlg-face .ca-emblem')?.textContent, p.box().value].join(' | '));
    click(fillIn(p.el));
    await settle();
    const filled = `${DRAFT.name} | ${DRAFT.emoji} | ${DRAFT.instructions}`;
    expect([...seen].filter((s) => s.startsWith(DRAFT.name))).toEqual([filled]);
    seen.clear();
    click(byText(p.el, 'button', 'Back to your words'));
    expect([...seen].filter((s) => !s.endsWith(WORDS)), 'nor the other way round').toEqual([]);
    expect(seen.size).toBeGreaterThan(0);
  });

  it('keeps its instructions where the box is left just as they come', async () => {
    const p = await page({ lanes: [atlas], mcp });
    engine.answer('draft_bot', DRAFT);
    write(p.box(), WORDS);
    onCommit = () => {
      if (p.name().value !== DRAFT.name) return;
      onCommit = () => {};
      p.box().dispatchEvent(new FocusEvent('focusout', { bubbles: true }));
    };
    click(fillIn(p.el));
    await settle();
    expect([p.name().value, p.box().value]).toEqual([DRAFT.name, DRAFT.instructions]);
  });

  it('leaves what you set yourself as you set it', async () => {
    const p = await page({ lanes: [atlas], mcp });
    engine.answer('draft_bot', DRAFT);
    write(p.box(), WORDS);
    write(p.name(), 'Ship log');
    write(p.often(), 'daily');
    click(fillIn(p.el));
    await settle();
    expect([p.name().value, p.often().value, p.box().value]).toEqual(['Ship log', 'daily', DRAFT.instructions]);
  });

  it('goes by your answers, from your own words, and leaves them if you skip', async () => {
    const p = await page({ lanes: [atlas], mcp });
    engine.answer('draft_bot', { ...DRAFT, questions: [ASKS] });
    write(p.box(), WORDS);
    click(fillIn(p.el));
    await settle();
    const own = p.el.querySelector<HTMLInputElement>('.ca-question-own')!;
    // Return there would otherwise make the bot: the page is a form.
    const enter = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
    act(() => own.dispatchEvent(enter));
    expect(enter.defaultPrevented).toBe(true);
    engine.answer('draft_bot', { ...DRAFT, instructions: 'Write up what shipped, for customers.' });
    click(byText(p.el, '.ca-question-choice', 'Customers'));
    click(byText(p.el, 'button', 'Use my answer'));
    await settle();
    expect(asked()[1]).toMatchObject({ words: WORDS, answers: [{ question: 'Who reads it?', answer: 'Customers' }] });
    expect(asked()[1], 'on the one with Slack, which you didn’t pick').toMatchObject({ account: 'kestrel', lent: true });
    expect(p.box().value).toBe('Write up what shipped, for customers.');
    expect(p.el.querySelector('.ca-botnew-asks')).toBeNull();
    // Still the words you wrote, not what was made of them the first time.
    click(byText(p.el, 'button', 'Back to your words'));
    expect(p.box().value).toBe(WORDS);
    engine.answer('draft_bot', { ...DRAFT, questions: [ASKS] });
    click(fillIn(p.el));
    await settle();
    click(byText(p.el, '.ca-botnew-asks button', 'Skip'));
    expect([p.el.querySelector('.ca-botnew-asks'), p.box().value]).toEqual([null, DRAFT.instructions]);
  });

  /** Filled in, with a question answered by a press on *Customers*. */
  const answered = async (p: Awaited<ReturnType<typeof page>>) => {
    engine.answer('draft_bot', { ...DRAFT, questions: [ASKS] });
    write(p.box(), WORDS);
    click(fillIn(p.el));
    await settle();
    click(byText(p.el, '.ca-question-choice', 'Customers'));
  };
  const workIn = async (p: Awaited<ReturnType<typeof page>>, project: string) => {
    click(p.el.querySelector('[aria-label="Where its sessions start"]'));
    await settle();
    click(byText(p.el, '.ca-picker-section', project)?.querySelector('[role="option"]'));
  };
  const kestrel = fx.lane({ path: '/Users/me/projects/kestrel', project: 'Kestrel', origin: 'main' });

  it('leaves what you set yourself through an answer too, and where it works with the box cleared', async () => {
    const p = await page({ lanes: [atlas, kestrel], mcp });
    write(p.name(), 'Ship log');
    await workIn(p, 'Kestrel');
    await answered(p);
    click(byText(p.el, 'button', 'Use my answer'));
    await settle();
    expect(asked().map((a) => a.folder)).toEqual([kestrel.path, kestrel.path]);
    expect(p.name().value).toBe('Ship log');
    write(p.box(), '');
    write(p.box(), 'Tell me when the Kestrel build breaks.');
    act(() => p.el.querySelector('form')!.requestSubmit());
    await settle();
    expect(p.made()).toMatchObject([{ bot: { name: 'Ship log', folder: kestrel.path } }]);
  });

  it('keeps your answer and the way back to your words when an answer can’t be gone by, or is stopped', async () => {
    const p = await page({ lanes: [atlas], mcp });
    await answered(p);
    const use = () => byText(p.el, 'button', 'Use my answer') as HTMLButtonElement | undefined;
    engine.answer('draft_bot', () => { throw 'claude2 is at its limit.'; });
    click(use());
    await settle();
    expect(p.el.querySelector('.ca-botform-ask .ca-form-error')?.textContent).toBe('claude2 is at its limit.');
    expect([use()?.disabled, fillIn(p.el)], 'the answer is there to use again').toEqual([false, undefined]);
    let answer = (_: BotDraft) => {};
    engine.answer('draft_bot', () => new Promise<BotDraft>((done) => (answer = done)));
    click(use());
    expect(p.el.textContent).toContain('Working out the rest');
    expect([use(), p.el.querySelector('.ca-form-error')]).toEqual([undefined, null]);
    click(byText(p.el, 'button', 'Stop'));
    act(() => answer({ ...DRAFT, instructions: 'Too late.' }));
    await settle();
    expect([use()?.disabled, p.box().value]).toEqual([false, DRAFT.instructions]);
    // Gone back from while it works, what comes of it is dropped as well.
    click(use());
    click(byText(p.el, 'button', 'Back to your words'));
    act(() => answer({ ...DRAFT, instructions: 'Too late.' }));
    await settle();
    expect([p.box().value, p.name().value]).toEqual([WORDS, '']);
    expect(asked().slice(1).every((a) => a.words === WORDS)).toBe(true);
  });

  it('goes by an account you picked, which no connector it needs takes it off', async () => {
    const p = await page({ lanes: [atlas], mcp });
    click(p.el.querySelector('.ca-agentbox [data-picker-trigger]'));
    await settle();
    // Auto's own line, ahead of it, says it would start on it.
    const line = [...p.el.querySelectorAll('.ca-agentbox [role="option"]')].find((o) => !o.textContent!.startsWith('Auto') && o.textContent!.includes('atlas'));
    expect(line).toBeDefined();
    click(line);
    await answered(p);
    click(byText(p.el, 'button', 'Use my answer'));
    await settle();
    expect(asked().map((a) => [a.account, a.lent])).toEqual([['atlas', false], ['atlas', false]]);
  });

  it('works its times out again once you’ve gone back from ones you changed', async () => {
    const p = await page({ lanes: [atlas], mcp });
    engine.answer('draft_bot', DRAFT);
    write(p.box(), WORDS);
    click(fillIn(p.el));
    await settle();
    write(p.often(), 'daily');
    click(byText(p.el, 'button', 'Back to your words'));
    click(fillIn(p.el));
    await settle();
    expect(p.often().value).toBe('weekly');
  });

  it('never writes over words you changed or stopped it for, and says why it couldn’t', async () => {
    const p = await page();
    let answer = (_: BotDraft) => {};
    engine.answer('draft_bot', () => new Promise<BotDraft>((done) => (answer = done)));
    write(p.box(), WORDS);
    click(fillIn(p.el));
    expect(p.el.textContent).toContain('Working out the rest');
    write(p.box(), `${WORDS}, but only on fridays`);
    expect(fillIn(p.el), 'nothing to wait for').toBeDefined();
    expect(p.el.textContent).not.toContain('Working out the rest');
    act(() => answer(DRAFT));
    await settle();
    expect([p.box().value, p.name().value]).toEqual([`${WORDS}, but only on fridays`, '']);
    click(fillIn(p.el));
    click(byText(p.el, 'button', 'Stop'));
    act(() => answer(DRAFT));
    await settle();
    expect(p.name().value).toBe('');
    engine.answer('draft_bot', () => { throw 'claude2 is at its limit.'; });
    click(fillIn(p.el));
    await settle();
    expect(p.el.querySelector('.ca-botform-ask .ca-form-error')?.textContent).toBe('claude2 is at its limit.');
    expect(fillIn(p.el)).toBeDefined();
  });

  it('leaves it on Auto where that keeps to a boundary, and says which account outside has what it needs', async () => {
    const p = await page({ lanes: [atlas, sealed], mcp }, bounded);
    const needs = () => p.el.querySelector('.ca-botform-needs')?.textContent;
    // Its own words say where it works, whose Auto keeps to the boundary Slack is outside.
    engine.answer('draft_bot', { ...DRAFT, project: 'Sealed' });
    write(p.box(), WORDS);
    // What was on the page at any moment, as the bot goes there.
    const shown: (string | undefined)[] = [];
    onCommit = () => shown.push(needs());
    click(fillIn(p.el));
    await settle();
    onCommit = () => {};
    const outside = 'Slack is connected on kestrel, outside the boundary Auto keeps to (northwind). To run the bot there, pick it in the box above.';
    expect([...new Set(shown.filter(Boolean))]).toEqual([outside]);
    // Somewhere else, Auto may start it anywhere, so the page puts it on the one that has it.
    click(byText(p.el, 'button', 'Back to your words'));
    engine.answer('draft_bot', DRAFT);
    click(fillIn(p.el));
    await settle();
    expect(needs()).toBe('Slack, on kestrel');
    click(byText(p.el, 'button', 'Back to your words'));
    engine.answer('draft_bot', { ...DRAFT, project: 'Sealed' });
    click(fillIn(p.el));
    await settle();
    expect(needs()).toBe(outside);
    act(() => p.el.querySelector('form')!.requestSubmit());
    await settle();
    expect(p.made()[0].bot).toMatchObject({ folder: sealed.path, account: '' });
  });

  it('takes a bot it put on an account back to Auto, once the settings say Auto keeps to a boundary', async () => {
    const reads: ((settings: unknown) => void)[] = [];
    const p = await page({ lanes: [sealed], mcp }, () => new Promise((r) => reads.push(r)));
    engine.answer('draft_bot', { ...DRAFT, project: 'Sealed' });
    write(p.box(), WORDS);
    click(fillIn(p.el));
    await settle();
    expect(p.el.querySelector('.ca-botform-needs')?.textContent).toBe('Slack, on kestrel');
    act(() => reads.forEach((r) => r(bounded)));
    await settle();
    expect(p.el.querySelector('.ca-botform-needs')?.textContent).toContain('outside the boundary Auto keeps to (northwind)');
    act(() => p.el.querySelector('form')!.requestSubmit());
    await settle();
    expect(p.made()[0].bot).toMatchObject({ account: '' });
  });

  it('ends with the box cleared, what it was put on with it', async () => {
    const p = await page({ lanes: [atlas], mcp });
    engine.answer('draft_bot', DRAFT);
    write(p.box(), WORDS);
    click(fillIn(p.el));
    await settle();
    write(p.box(), '');
    write(p.box(), 'Tell me when the Kestrel build breaks.');
    expect(p.el.querySelector('.ca-botform-needs')).toBeNull();
    act(() => p.el.querySelector('form')!.requestSubmit());
    await settle();
    expect(p.made()[0].bot).toMatchObject({ folder: '', account: '' });
  });
});
