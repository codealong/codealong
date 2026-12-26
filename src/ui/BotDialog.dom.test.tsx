// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import type { ReactNode } from 'react';
import { blankSchedule } from '../schedules';
import * as fx from '../testing/fixtures';
import type { ScheduleItem } from '../types';
import { closeBotDialog, leaveBotPage, openBotDialog, openBotOf } from '../botDialog';
import { BotDialog, drafterIn } from './BotDialog';
import { BotPageHost } from './MainDialogs';

// Each is taken down as its test ends: left up, one with no emoji asks for one a moment after its
// name settles (BotFacePicker.tsx), by when the last test's page can be gone, which fails the run.
const roots: Root[] = [];
afterEach(() => {
  for (const r of roots.splice(0)) act(() => r.unmount());
});

function render(node: ReactNode) {
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  roots.push(root);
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
  engine.answer('file_text', () => new Promise(() => {}));
  engine.answer('get_config', () => new Promise(() => {}));
  // An emoji for one that has none, picked for it as it opens (BotFacePicker.tsx `useBotFace`).
  engine.answer('bot_emoji', ['🛡️']);
  const shown = vi.fn();
  const el = render(<BotDialog page={{ back: 'Sessions' }} bot={b} board={fx.board({ schedules, bots: [b], projects: [{ name: 'Northwind', lanes: 1, repos: [] }] })} now={fx.NOW} onShowSchedule={shown} />);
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

describe('drafting your replies to teammates’ agents', () => {
  const at = (id: string, over = {}) => fx.bot({ id, name: id, project: 'Northwind', draftsReplies: true, ...over });

  it('is one bot of a project’s: the first set to that something can wake here', () => {
    const bots = [at('paused', { paused: true }), at('gone', { archivedAt: 1 }), at('@mini:b'), at('off', { draftsReplies: undefined }), at('Triage'), at('Second')];
    expect(drafterIn(bots, 'Northwind', '')).toBe('Triage');
    expect(drafterIn(bots, 'Northwind', 'Triage')).toBe('Second');
    expect(drafterIn(bots, 'Kestrel', '')).toBeUndefined();
    expect(drafterIn(bots, undefined, '')).toBeUndefined();
  });

  it('is set in its Team tab, saved with the rest, and not while another does it', async () => {
    const lane = fx.lane({ path: '/Users/me/projects/northwind-app', project: 'Northwind' });
    const here = fx.bot({ id: 'b-ops', name: 'Ops', folder: lane.path, project: 'Northwind' });
    const open = async (others: ReturnType<typeof fx.bot>[]) => {
      engine.answer('file_text', () => new Promise(() => {}));
      engine.answer('get_config', () => new Promise(() => {}));
      engine.answer('bot_emoji', ['🛡️']);
      const el = render(<BotDialog page={{ back: 'Sessions' }} bot={here} board={fx.board({ bots: [here, ...others], lanes: [lane] })} now={fx.NOW} />);
      await settle();
      click(byText(el, '[role="tab"]', 'Team'));
      const label = byText(el, 'label', 'Draft my replies to teammates’ agents')!;
      return { el, label, box: label.querySelector('input')! };
    };
    const taken = await open([at('Triage')]);
    expect(taken.box.disabled).toBe(true);
    expect(taken.label.getAttribute('title')).toBe('Triage drafts them for Northwind. Turn that off first.');
    const free = await open([]);
    expect(free.box.disabled).toBe(false);
    act(() => free.box.click());
    engine.answer('bot_op', () => new Promise(() => {}));
    click([...free.el.querySelectorAll('button')].find((b) => b.textContent === 'Save'));
    await settle();
    expect(engine.sent('bot_op')).toMatchObject([{ op: { op: 'save', bot: { id: 'b-ops', draftsReplies: true } } }]);
  });

  it('is offered as you make one, not while another bot does it there', async () => {
    const lane = fx.lane({ path: '/Users/me/projects/northwind-app', project: 'Northwind' });
    const making = async (bots: ReturnType<typeof fx.bot>[]) => {
      engine.answer('get_config', () => new Promise(() => {}));
      engine.answer('bot_emoji', ['🛡️']);
      const el = render(<BotDialog page={{ back: 'Sessions' }} bot={null} folder={lane.path} board={fx.board({ bots, lanes: [lane] })} now={fx.NOW} />);
      await settle();
      return byText(el, 'label', 'Draft my replies to teammates’ agents')!;
    };
    const taken = await making([at('Triage')]);
    expect(taken.querySelector('input')!.disabled).toBe(true);
    expect(taken.getAttribute('title')).toBe('Triage drafts them for Northwind. Turn that off first.');
    expect((await making([at('Triage', { project: 'Kestrel' })])).querySelector('input')!.disabled).toBe(false);
  });
});

describe('leaving Bot settings', () => {
  const went: [string, string][] = [];
  const other = fx.bot({ id: 'b-rel', slug: 'release', name: 'Release captain' });

  /** The page as the window hosts it, open on `on`. */
  async function page(on: 'new' | typeof bot = bot) {
    engine.answer('file_text', () => new Promise(() => {}));
    engine.answer('get_config', () => new Promise(() => {}));
    engine.answer('bot_emoji', ['🛡️']);
    const el = render(<BotPageHost board={fx.board({ schedules, bots: [bot, other] })} devices={null} now={fx.NOW} back="Sessions" report={{ error: () => {}, info: () => {} }} onShowSchedule={() => {}} onShowBot={() => {}} onShowSession={(...a) => went.push(a)} />);
    act(() => openBotDialog(on));
    await settle();
    return el;
  }
  const rename = (el: Element, name: string) =>
    act(() => {
      const field = el.querySelector<HTMLInputElement>('.ca-botdlg-name')!;
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(field, name);
      field.dispatchEvent(new Event('input', { bubbles: true }));
    });
  const named = (el: Element) => el.querySelector<HTMLInputElement>('.ca-botdlg-name')?.value;
  const asked = (el: Element) => el.querySelector('.ca-scrim h2')?.textContent;
  afterEach(() => act(() => { closeBotDialog(); closeBotDialog(); }));

  it('goes straight away with nothing changed, by the way back or as the window goes elsewhere', async () => {
    const el = await page();
    expect(el.querySelector('.ca-panelback')?.textContent).toBe('Sessions');
    click(el.querySelector('.ca-panelback'));
    expect(named(el)).toBeUndefined();
    act(() => openBotDialog(bot));
    await settle();
    act(() => leaveBotPage());
    expect(named(el)).toBeUndefined();
  });

  it('asks about what you changed, and stays, or drops it and goes on to the bot you picked', async () => {
    const el = await page();
    rename(el, 'Operations');
    act(() => openBotDialog(other));
    expect(asked(el)).toBe('Save your changes?');
    click(byText(el.querySelector('.ca-scrim')!, 'button', 'Keep editing'));
    expect([named(el), asked(el)]).toEqual(['Operations', undefined]);
    act(() => openBotDialog(other));
    click(byText(el.querySelector('.ca-scrim')!, 'button', 'Discard'));
    await settle();
    expect([named(el), asked(el)]).toEqual(['Release captain', undefined]);
  });

  it('saves from there and goes on, and stays saying why when it can’t', async () => {
    const el = await page();
    rename(el, 'Operations');
    engine.answer('bot_op', () => { throw 'Another bot has that name.'; });
    act(() => leaveBotPage());
    click(byText(el.querySelector('.ca-scrim')!, 'button', 'Save'));
    await settle();
    expect([named(el), asked(el), el.querySelector('.ca-form-error')?.textContent]).toEqual(['Operations', undefined, 'Another bot has that name.']);
    engine.answer('bot_op', { id: 'b-ops', slug: 'ops' });
    act(() => leaveBotPage());
    click(byText(el.querySelector('.ca-scrim')!, 'button', 'Save'));
    await settle();
    expect(engine.sent('bot_op').at(-1)).toMatchObject({ op: { op: 'save', bot: { name: 'Operations' } } });
    expect(named(el)).toBeUndefined();
  });

  it('makes a bot of a session of yours, filled in from it, then shows it', async () => {
    const el = await page();
    act(() => openBotOf(fx.session({ key: 'claude:c:epic', title: 'Move checkout', account: 'work' }), fx.lane({ id: '/app', path: '/app' })));
    await settle();
    expect(named(el)).toBe('Move checkout');
    expect(el.querySelector('.ca-dialog-lede')?.textContent).toContain('“Move checkout” goes on as its first');
    // Nothing of yours to lose yet: it goes without asking.
    act(() => leaveBotPage());
    expect(named(el)).toBeUndefined();
    act(() => openBotOf(fx.session({ key: 'claude:c:epic', title: 'Move checkout', account: 'work' }), fx.lane({ id: '/app', path: '/app' })));
    await settle();
    rename(el, 'Checkout');
    engine.answer('bot_op', { id: 'b-new', slug: 'checkout' });
    click(byText(el, 'button[type="submit"]', 'Make bot'));
    act(() => el.querySelector('form')?.requestSubmit());
    await settle();
    expect(engine.sent('bot_op').filter((a) => (a.op as { op: string }).op === 'adopt').at(-1)).toMatchObject({ op: { op: 'adopt', session: 'claude:c:epic', bot: { name: 'Checkout', slug: 'checkout', account: 'work' } } });
    expect(went.at(-1)).toEqual(['/app', 'claude:c:epic']);
    expect(named(el)).toBeUndefined();
  });

  it('asks about a new bot only once something is written, which can’t be made without its prompt', async () => {
    const el = await page('new');
    act(() => leaveBotPage());
    expect(named(el)).toBeUndefined();
    act(() => openBotDialog('new'));
    await settle();
    rename(el, 'Triage');
    act(() => leaveBotPage());
    expect(asked(el)).toBe('Make this bot?');
    expect((byText(el.querySelector('.ca-scrim')!, 'button', 'Make bot') as HTMLButtonElement).disabled).toBe(true);
  });
});

describe('Bot settings’ Team', () => {
  it('turns on asking it for its project’s team, a change Save makes', async () => {
    const { el, shown } = await settings();
    click(byText(el, '[role="tab"]', 'Team'));
    expect(el.querySelector('.ca-botdlg-team')?.textContent).toContain('Team can ask it');
    // A chat of its own has no project, and so no team.
    expect(el.querySelector<HTMLInputElement>('.ca-botdlg-team input')?.disabled).toBe(true);
    expect(shown).not.toHaveBeenCalled();
  });

  it('edits and saves the quick-panel takes routing note without dirtying when cleared back to empty', async () => {
    const { el } = await settings(fx.bot({ id: 'b-ops', name: 'Ops', triggers: [] }));
    const field = el.querySelector<HTMLInputElement>('.ca-botdlg-takes')!;
    expect(field.value).toBe('');
    const type = (value: string) =>
      act(() => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(field, value);
        field.dispatchEvent(new Event('input', { bubbles: true }));
      });
    // Typing and clearing back to empty leaves no unsaved change on a bot that had no takes.
    type('temp');
    type('');
    click(byText(el, 'button', 'Cancel'));
    await settle();
    expect(el.querySelector('.ca-dialog-head h2')?.textContent).not.toBe('Save your changes?');

    const { el: el2 } = await settings(fx.bot({ id: 'b-ops', name: 'Ops', takes: 'Initial scope', triggers: [] }));
    const field2 = el2.querySelector<HTMLInputElement>('.ca-botdlg-takes')!;
    expect(field2.value).toBe('Initial scope');
    engine.answer('bot_op', { ...fx.bot({ id: 'b-ops', name: 'Ops', takes: 'Small UI tweaks and bug fixes' }) });
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(field2, 'Small UI tweaks and bug fixes');
      field2.dispatchEvent(new Event('input', { bubbles: true }));
    });
    click(byText(el2, 'button', 'Save'));
    await settle();
    const saved = engine.sent('bot_op').map((a) => a.op as { op: string; bot?: { takes?: string } }).find((o) => o.op === 'save');
    expect(saved?.bot?.takes).toBe('Small UI tweaks and bug fixes');
  });
});
