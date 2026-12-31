// @vitest-environment jsdom
import { act, engine, press, settle } from '../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import { useRef, useState } from 'react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { Reveal } from '../api';
import { readDraft, writeDraft } from '../drafts';
import type { NewSession } from '../newSession';
import { typeWhatsSaid } from '../talk';
import * as fx from '../testing/fixtures';
import type { Board, DevicesView, Skill, StartOptions, StartSpec } from '../types';
import { useNewSession } from '../useNewSession';
import { NewSessionHost } from './NewSession';

// The box's foot follows its own width with ResizeObserver, which jsdom omits.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;
// Nor does it scroll.
Element.prototype.scrollIntoView ??= () => {};

// New session as the main window has it: its box, the rows over it, and what's kept of it while it's
// put away. Northwind's app has a triage bot, and the Mac mini has the app too.
const APP = '/r/northwind/app';
const MINI = 'mini';
const TRIAGE = 'claude:northwind:triage';
const triage = fx.bot({ id: 'b-triage', slug: 'triage', name: 'Triage', project: 'Northwind', account: 'northwind', session: TRIAGE, wrote: { at: Date.now(), times: 5 } });
const board = (over: Partial<Board> = {}): Board =>
  fx.board({
    projects: [{ name: 'Northwind', lanes: 1, repos: [{ name: 'app', lanes: 1, folder: false }] }],
    lanes: [fx.lane({ id: APP, project: 'Northwind', repo: 'app', repoSlug: 'northwind/app', origin: 'main', sessions: [fx.session({ key: TRIAGE, title: 'Triage', bot: { id: 'b-triage', slug: 'triage', name: 'Triage', n: 1, current: true } as never })] })],
    bots: [triage],
    todos: [fx.todo({ id: 't1', title: 'Ship the login', project: 'Northwind' })],
    devices: { enabled: true } as Board['devices'],
    ...over,
  });
const DEVICES: DevicesView = fx.devicesView({
  devices: [fx.deviceView({ short: MINI, name: 'Mac mini', online: true, remoteControl: true })],
  lanes: [fx.lane({ id: `@${MINI}:${APP}`, project: 'Northwind', repo: 'app', repoSlug: 'northwind/app', origin: 'main' })],
});
const OPTIONS: StartOptions = {
  accounts: [fx.startAccount({ name: 'northwind', places: [{ place: 'codealong', label: 'Codealong' }, { place: 'terminal', label: 'Ghostty' }], chosen: 'codealong', models: [{ id: 'opus', label: 'Opus' }], efforts: [{ id: 'high', label: 'High' }] })],
  codexProjects: [],
  claudeModels: [],
};
const REVIEW: Skill = { name: 'review', description: 'Reviews the changes', typed: true, byModel: false, written: { claude: '/review' }, uses: 3, lastUsed: 0 };
const PROMPT = 'Look at why the login page is slow';

let root: Root | null = null;
let revealed: Reveal[] = [];
let said: string[] = [];
let open: (ask: Partial<NewSession>) => void = () => {};
/** Another view takes the panel's place, or gives it back. */
let away: (on: boolean) => void = () => {};
/** Another row is picked. */
let pick: (key: string) => void = () => {};

function Window() {
  const [selectedKey, setSelected] = useState('row-a');
  const [gone, setGone] = useState(false);
  const reveal = useRef<(r: Reveal) => void>(() => {});
  const report = { error: (m: string) => void said.push(m), info: (m: string) => void said.push(m) };
  const [on] = useState(board);
  const news = useNewSession({ selectedKey, board: on, deviceLanes: DEVICES.lanes, reveal, setBoxFocus: () => {}, report });
  reveal.current = (r) => {
    if (r.kind === 'new') news.openNew(r.ask, selectedKey, r.sent, 'sessions');
    else revealed.push(r);
  };
  open = (ask) => news.openNew({ laneId: APP, project: 'Northwind', ...ask }, selectedKey, undefined, 'todo');
  away = setGone;
  pick = setSelected;
  return gone ? null : <NewSessionHost news={news} project="Northwind" board={on} devices={DEVICES} deviceLanes={DEVICES.lanes} reveal={reveal} setView={(v) => void said.push(`view ${v}`)} onSessionMenu={() => {}} report={report} />;
}

const q = <E extends Element = HTMLElement>(s: string) => document.querySelector<E>(s);
const box = () => q<HTMLTextAreaElement>('.ca-newsess .ca-composer-field textarea')!;
const rows = () => Array.from(document.querySelectorAll('.ca-newsess-list .ca-quick-row-title'), (el) => el.textContent);
const lit = () => q('.ca-newsess-list .ca-quick-row.is-active .ca-quick-row-title')?.textContent ?? null;
const chipSays = (key: string) => Array.from(document.querySelectorAll<HTMLElement>('.ca-newsess .ca-composer-footrow [data-picker-trigger]')).find((c) => c.title.includes(key))?.querySelector('span')?.textContent ?? null;
const note = () => q('.ca-newsess > .ca-quick-said')?.textContent ?? null;
const starts = () => engine.sent('start_from_quick').map((a) => (a.spec as StartSpec).prompt);
const click = (el: Element | null | undefined) => act(() => (el as HTMLElement).click());

async function write(text: string) {
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(box(), text);
    box().setSelectionRange(text.length, text.length);
    box().dispatchEvent(new Event('input', { bubbles: true }));
  });
  await settle();
}
async function show(ask: Partial<NewSession> = {}) {
  act(() => open(ask));
  await settle();
  await settle();
  act(() => box().focus());
}
/** The start under way, or the next, is turned down. */
const turnsDown = () =>
  engine.answer('start_from_quick', () => {
    throw new Error('That account is signed out.');
  });

beforeEach(async () => {
  revealed = [];
  said = [];
  engine.answer('start_options', OPTIONS);
  engine.answer('device_start_options', OPTIONS);
  engine.answer('send_to_bot', { message: 'Sent.', opened: false });
  engine.answer('send_to_session', { message: 'Sent.', opened: false });
  engine.answer('skills', (args: Record<string, unknown>) => ({ folders: (args.folders as string[]).map((folder) => ({ folder, skills: [REVIEW] })), accounts: [] }));
  const host = document.createElement('div');
  document.body.append(host);
  root = createRoot(host);
  act(() => root!.render(<Window />));
  await settle();
});
afterEach(() => {
  act(() => root?.unmount());
  root = null;
});

describe('⏎ in New session’s box', () => {
  it('starts what’s written, on what the box is set to', async () => {
    await show();
    expect(rows()).toEqual(['Triage', 'Ship the login']);
    press('Enter');
    expect(starts()).toEqual([]);
    await write(PROMPT);
    press('Enter');
    expect(engine.sent('start_from_quick')).toMatchObject([{ spec: { prompt: PROMPT, laneId: APP, account: 'northwind' } }]);
  });

  it('sends to a bot named with an @, whose settings aren’t the box’s, and finishes the name first', async () => {
    await show();
    await write('@tri');
    expect(lit()).toBe('Triage');
    press('Enter');
    await settle();
    expect(box().value).toBe('@triage ');
    await write('@triage look at the login page');
    expect([lit(), !!q('.ca-composer-footrow.is-aside')]).toEqual(['Triage', true]);
    press('Enter');
    await settle();
    expect([starts(), engine.sent('send_to_bot').map((a) => a.text), revealed]).toEqual([[], ['look at the login page'], [{ kind: 'bot', id: 'b-triage' }]]);
  });

  it('finishes a skill’s name while it’s being typed, and then starts it', async () => {
    await show();
    await write('/rev');
    await settle();
    expect(lit()).toBe('/review');
    press('Enter');
    await settle();
    expect([box().value, starts()]).toEqual(['/review ', []]);
    press('Enter');
    expect(starts()).toEqual([expect.stringContaining('review')]);
  });

  it('starts nothing where it finds nobody to send to', async () => {
    await show();
    await write(PROMPT);
    press('Up');
    expect(lit()).toBe('Another bot or session…');
    press('Enter');
    await settle();
    await write('zebra');
    expect(rows()).toEqual([]);
    press('Enter');
    expect(starts()).toEqual([]);
    press('Esc');
    expect(box().value).toBe(PROMPT);
  });

  it('ends what’s being said into it, to read over, rather than start without that', async () => {
    typeWhatsSaid();
    await show();
    await write(PROMPT);
    act(() => box().focus());
    act(() => engine.emit('talk', { id: 1, phase: 'listening', to: 'looking', text: '', level: 0, standsIn: false }));
    press('Enter');
    expect([starts(), engine.sent('talk').map((a) => a.on)]).toEqual([[], [false]]);
    act(() => engine.emit('talk', { id: 1, phase: 'typed', to: 'looking', text: '', level: 0, standsIn: false }));
    press('Enter');
    expect(starts()).toEqual([PROMPT]);
  });
});

describe('New session’s box as a reply box', () => {
  it('says what runs it as a session does, where a session does, and where it starts at the left', async () => {
    await show({ agent: 'northwind|opus', effort: 'high', place: 'codealong' });
    const foot = q('.ca-newsess .ca-composer > .ca-composer-field > .ca-composer-footrow')!;
    const said = (s: string) => Array.from(foot.querySelectorAll(`${s} [data-picker-trigger]`), (c) => c.textContent);
    expect([said('.ca-composer-who'), said('.ca-composer-buttons')]).toEqual([['app', 'main', 'This machine'], ['northwindOpus · high']]);
    const send = foot.querySelector<HTMLButtonElement>('.ca-composer-buttons > .ca-composer-send:last-child')!;
    expect([send.getAttribute('aria-label'), send.disabled]).toEqual(['Start', true]);
    await write(PROMPT);
    expect(send.disabled).toBe(false);
    click(send);
    expect(engine.sent('start_from_quick')).toMatchObject([{ spec: { prompt: PROMPT, account: 'northwind', model: 'opus', effort: 'high' } }]);
  });
});

describe('New session’s box, put away and back', () => {
  it('is as it was after another view, on the machine picked too', async () => {
    await show();
    await write(PROMPT);
    press('Cmd+D');
    click(Array.from(document.querySelectorAll('.ca-picker-opt')).find((o) => o.textContent?.includes('Mac mini')));
    await settle();
    expect(chipSays('⌘D')).toBe('Mac mini');
    act(() => away(true));
    act(() => away(false));
    await settle();
    expect([chipSays('⌘D'), box().value]).toEqual(['Mac mini', PROMPT]);
  });

  it('is as it was after a start that failed, saying why until it’s changed', async () => {
    turnsDown();
    await show();
    press('Cmd+D');
    click(Array.from(document.querySelectorAll('.ca-picker-opt')).find((o) => o.textContent?.includes('Mac mini')));
    await settle();
    await write(PROMPT);
    // A menu closed gives the box the keyboard back at the next frame.
    act(() => box().focus());
    press('Enter');
    await settle();
    expect([chipSays('⌘D'), box().value, note()]).toEqual(['Mac mini', PROMPT, 'That account is signed out.']);
    await write(`${PROMPT}, please`);
    act(() => away(true));
    act(() => away(false));
    await settle();
    expect([box().value, note()]).toEqual([`${PROMPT}, please`, null]);
  });

  it('keeps what was changed of a todo’s prompt for the todo, unlinked or not, and closes to where it opened from', async () => {
    writeDraft('new', 'half a thought');
    await show({ prompt: 'Ship the login', todos: ['t1'] });
    expect(box().value).toBe('Ship the login');
    await write('Ship the login today');
    click(Array.from(document.querySelectorAll('.ca-newsess .ca-linkbtn')).find((b) => b.textContent?.includes('Don’t link')));
    act(() => away(true));
    act(() => away(false));
    await settle();
    expect([box().value, q('.ca-quick-todo')]).toEqual(['Ship the login today', null]);
    click(q('.ca-newsess [aria-label="Close"]'));
    expect([q('.ca-newsess'), said]).toEqual([null, ['view todo']]);
    await show({ prompt: 'Ship the login', todos: ['t1'] });
    expect(box().value).toBe('Ship the login today');
    await show();
    expect(box().value).toBe('half a thought');
  });

  it('gives the next one what was changed of a prompt it was opened on, and never another prompt', async () => {
    await show({ prompt: 'From the team chat' });
    await write('From the team chat, shorter');
    await show({ prompt: 'Another message' });
    expect(box().value).toBe('Another message');
    await write('Another message, edited');
    await show();
    expect(box().value).toBe('Another message, edited');
  });
});

describe('words that went off and came back', () => {
  it('are New session’s again when a send fails, ahead of what was written there since', async () => {
    let fail: (e: Error) => void = () => {};
    engine.answer('send_to_bot', () => new Promise((_, reject) => (fail = reject)));
    await show({ prompt: 'From the team chat' });
    press('Up');
    press('Up');
    expect(lit()).toBe('Triage');
    press('Enter');
    await settle();
    expect(q('.ca-newsess')).toBeNull();
    await show();
    await write('Something else');
    await act(async () => fail(new Error('The bot is paused.')));
    await settle();
    expect(box().value).toBe('From the team chat\n\nSomething else');
    expect(said.at(-1)).toContain('Triage didn’t get it');
  });

  it('are New session’s again when a start fails once you’ve gone on, which the window says', async () => {
    let fail: (e: Error) => void = () => {};
    engine.answer('start_from_quick', () => new Promise((_, reject) => (fail = reject)));
    await show();
    await write(PROMPT);
    press('Enter');
    await settle();
    act(() => pick('row-b'));
    expect(q('.ca-newsess')).toBeNull();
    await act(async () => fail(new Error('That account is signed out.')));
    await settle();
    expect([said, readDraft('new')]).toEqual([['northwind didn’t start: That account is signed out. What you wrote is in New session.'], PROMPT]);
  });
});

describe('New session’s project menu', () => {
  it('opens with no row to be over, as on a todo’s start', async () => {
    await show({ prompt: 'Ship the login', todos: ['t1'] });
    expect(rows()).toEqual([]);
    press('Cmd+P');
    expect(q<HTMLInputElement>('.ca-newsess .ca-composer-field .ca-picker-filter')?.placeholder).toBe('Project');
  });
});
