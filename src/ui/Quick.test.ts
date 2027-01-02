// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, engine, press, settle, type } from '../testing/dom';
import { createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import type { QuickOpen } from '../api';
import { setPlatform, type Platform } from '../platform';
import { QUICK_PLACEHOLDER, SEND_TO_PLACEHOLDER } from '../quick';
import { blankSchedule } from '../schedules';
import * as fx from '../testing/fixtures';
import { withAttachments } from '../todos';
import { DEVICES_OFF, type AutoPick, type Board, type DevicesView, type Route, type Skill, type StartOptions } from '../types';
import { Quick } from './Quick';

// The quick panel's keyboard, as a key pressed on its page comes to it: the whole page (Quick.tsx)
// mounted over the engine's stand-in and opened as quick.rs opens it (`window.__quickOpen`), with
// the keyboard where an open puts it, in the box. What a key did is read off the page (the row
// selected, the menu open, what the box holds) and off what the page asked of the engine. Every
// test is pressed twice, as macOS has the keys and as Linux does (platform.ts): the chords are
// written once, for macOS, and `press` sends what the platform's keyboard would.
//
// The keys are the box's own and the panel's, wherever the keyboard is in it. The tests go
// through the page, so they hold the keys wherever the code that has them is kept. Sessions,
// accounts and prompts here are made up.

const PLATFORMS: Platform[] = ['mac', 'linux'];

// The panel follows an open menu's height with ResizeObserver, which jsdom omits.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;

// The day is the tests' own, whatever the day they're run on: the panel lists the sessions begun
// in the last day, and says how long ago things were, by the clock. Only the date is made up;
// what waits on a timer (typing that pauses, an answer coming) waits as it does in the app.
beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'], now: fx.NOW });
});
afterEach(() => {
  vi.useRealTimers();
});

// Northwind's app has Kestrel, which needs you, and Wren, whose turn ended; Atlas's site has
// Cedar, at work on what it began three days ago, so it's none of the last day's sessions. A todo
// is ready to start in the app, and a PR there waits on your review.
const APP = '/r/northwind/app';
const SITE = '/r/atlas/site';
const KESTREL = 'claude:northwind:kestrel';
const WREN = 'claude:northwind:wren';
const CEDAR = 'claude:atlas:cedar';
const REVIEW = 'northwind/app#12';
const TODO = 'todo:t1';
const COMPOSE = 'compose';
const DAY = 24 * 60 * 60 * 1000;
/** The rows of the panel with nothing typed, in order. */
const LISTED = [KESTREL, REVIEW, WREN, TODO];
/** A prompt, which Send to can send, and a word, which only finds. */
const PROMPT = 'fix the login page';

function board(over: Partial<Board> = {}): Board {
  return fx.board({
    projects: [
      { name: 'Northwind', lanes: 1, repos: [{ name: 'app', lanes: 1, folder: false }] },
      { name: 'Atlas', lanes: 1, repos: [{ name: 'site', lanes: 1, folder: false }] },
    ],
    lanes: [
      fx.lane({
        id: APP,
        project: 'Northwind',
        repo: 'app',
        repoSlug: 'northwind/app',
        origin: 'main',
        sessions: [fx.session({ key: KESTREL, title: 'Kestrel', status: 'needs', live: true, pid: 4242 }), fx.session({ key: WREN, title: 'Wren', status: 'unread' })],
      }),
      fx.lane({ id: SITE, project: 'Atlas', repo: 'site', repoSlug: 'atlas/site', origin: 'main', sessions: [fx.session({ key: CEDAR, title: 'Cedar', status: 'working', live: true, pid: 4243, startedAt: fx.NOW - 3 * DAY })] }),
    ],
    todos: [fx.todo({ id: 't1', title: 'Ship the login', project: 'Northwind', worktrees: [APP] })],
    prs: [fx.prItem({ repoSlug: 'northwind/app', number: 12, title: 'Kestrel login', project: 'Northwind', reviewRequested: true })],
    ...over,
  });
}

/** What the engine says Auto or a group starts first. */
const first = (account: string): AutoPick => ({ account, reason: 'first', resetsAt: null });

/** One account, which starts in the terminal or in the background. */
const OPTIONS: StartOptions = {
  accounts: [
    fx.startAccount({
      name: 'northwind',
      places: [
        { place: 'terminal', label: 'Terminal' },
        { place: 'background', label: 'Background' },
      ],
      chosen: 'terminal',
    }),
  ],
  codexProjects: [],
  claudeModels: [],
};

// A Mac mini is linked and connected, with a checkout of the app too.
const MINI = 'a1b2c3d4e5';
const MINI_APP = `@${MINI}:/r/northwind/app`;
const withMini = (over: Partial<Board> = {}): Board => board({ devices: { ...DEVICES_OFF, enabled: true }, ...over });
const mini = (over: Partial<DevicesView['devices'][number]> = {}): DevicesView =>
  fx.devicesView({
    devices: [fx.deviceView({ short: MINI, name: 'Mac mini', online: true, remoteControl: true, ...over })],
    lanes: [fx.lane({ id: MINI_APP, project: 'Northwind', repo: 'app', repoSlug: 'northwind/app', origin: 'main', path: '/r/northwind/app' })],
  });

/** What a panel is opened with: what quick.rs hands the page, and what the engine answers it. */
interface Opening {
  board?: Board;
  open?: QuickOpen;
  options?: StartOptions;
  devices?: DevicesView;
  /** Prompts sent before, newest first, as the panel keeps them. */
  history?: string[];
  /** The skills of a repo, by its folder. */
  skills?: { folder: string; skills: Skill[] };
}

let root: Root | null = null;
/** Takes the panel off the page, with what it showed ahead of the board (ahead.ts): a prompt it
 *  sent stays on its session in every window until a board shows it, and in the next panel too,
 *  so each is dropped as another window drops one. */
function unmount(): void {
  const ahead = engine.calls.flatMap((c) => (c.cmd === 'plugin:event|emit' && c.args.event === 'ahead' ? [(c.args.payload as { put?: { id: string } }).put?.id] : []));
  for (const id of new Set(ahead)) if (id) act(() => engine.emit('ahead', { from: 'elsewhere', drop: id }));
  if (root) act(() => root?.unmount());
  root = null;
}
afterEach(unmount);

/** What the page reads of the engine by itself, as it comes up and as it lists. */
const READS = ['get_accounts', 'quick_shortcut', 'desktop_pins', 'start_options', 'quick_ready', 'devices', 'device_start_options', 'observe', 'skills', 'search_text', 'search_devices', 'route_quick', 'archived_sessions', 'dashboards_list', 'boards_list'];
/** What it keeps for the routing log of what you did with a prompt (routelog.rs), which isn't the keys' own. */
const NOTES = ['note_route'];
let told = 0;
/** What the page asked the engine to do since this was last read: each command with what it sent. */
function did(): string[] {
  const since = engine.calls.slice(told);
  told = engine.calls.length;
  return since.filter((c) => !READS.includes(c.cmd) && !NOTES.includes(c.cmd) && !c.cmd.startsWith('plugin:')).map((c) => `${c.cmd} ${JSON.stringify(c.args)}`);
}

const atlasBoard = (accounts = ['northwind']) => board({ apps: { ...board().apps, sessionTarget: { name: 'Atlas Desktop', accounts } } });
const footOption = (label: string) => Array.from(document.querySelectorAll<HTMLButtonElement>('.ca-picker-foot [role=radio]')).find((b) => b.textContent === label);
const atlasOption = () => footOption('Atlas Desktop');
const menuOption = (label: string) => Array.from(document.querySelectorAll<HTMLButtonElement>('.ca-picker-opt')).find((b) => b.querySelector('.ca-picker-title')?.textContent === label)!;
/** Where it runs, as the agent chip says it when that isn't the account's own place. */
const destination = () => document.querySelector('.ca-quick-chip-place')?.textContent;
/** The box's Start, whether it can start, and the line under the box. */
const startButton = () => document.querySelector<HTMLButtonElement>('.ca-quick-start')!;
const canStart = () => startButton().getAttribute('aria-disabled') === 'false';
const underBox = () => document.querySelector('.ca-quick-said')?.textContent ?? null;
/** A chip of the box's foot, by the key its tooltip names. */
const chip = (name: string) => Array.from(document.querySelectorAll<HTMLButtonElement>('.ca-quick-chip')).find((b) => new RegExp(`\\b${name} \\(`).test(b.title));
const chipSays = (name: string) => chip(name)?.querySelector('span')?.textContent ?? null;
const refocused = () => act(() => new Promise<void>((resolve) => requestAnimationFrame(() => resolve())));
async function pickAtlas() {
  await key('Cmd+O');
  act(() => atlasOption()!.click());
  await key('Cmd+O');
  await refocused();
}

const atlasStart = (laneId = APP, account = 'northwind', model: string | null = null, effort: string | null = null) =>
  `start_in_app ${JSON.stringify({ request: { target: 'Atlas Desktop', laneId, account, model, effort, prompt: PROMPT } })}`;
const HIDE = 'hide_quick {}';
const showSession = (laneId: string, key: string) => `show_main ${JSON.stringify({ reveal: { kind: 'session', laneId, key } })}`;
const answer = (key: string) => `show_waiting ${JSON.stringify({ context: { key, rename: false } })}`;
const start = (prompt: string, laneId = APP) => `start_from_quick ${JSON.stringify({ spec: { laneId, account: 'northwind', place: 'terminal', prompt, model: null, effort: null, worktree: false, todos: [] } })}`;
const send = (key: string, text: string) => `send_to_session ${JSON.stringify({ key, text, now: false })}`;

/** The panel, opened as its shortcut opens it: on a page of its own, whatever a test had up before. */
async function panel(opening: Opening = {}): Promise<void> {
  unmount();
  document.body.replaceChildren();
  window.localStorage.clear();
  engine.window('quick');
  engine.answer('desktop_pins', []);
  engine.answer('start_options', opening.options ?? OPTIONS);
  engine.answer('device_start_options', opening.options ?? OPTIONS);
  engine.answer('send_to_session', { message: null, opened: false });
  // What sessions said is looked through a moment after typing pauses: nothing said matches.
  engine.answer('search_text', { hits: [], building: false, off: false });
  engine.answer('search_devices', []);
  engine.answer('skills', (args: Record<string, unknown>) => ({ folders: (args.folders as string[]).map((folder) => ({ folder, skills: folder === opening.skills?.folder ? opening.skills.skills : [] })), accounts: [] }));
  if (opening.devices) engine.answer('devices', opening.devices);
  if (opening.history) window.localStorage.setItem('codealong.quick.history', JSON.stringify(opening.history));
  // jsdom lays nothing out, so it has nothing to scroll.
  Element.prototype.scrollIntoView = () => {};
  root = createRoot(document.body.appendChild(document.createElement('div')));
  act(() => root?.render(createElement(Quick)));
  await settle();
  await open(opening.open, opening.board);
}

/** Opens the panel that's on the page, as quick.rs does each time its shortcut is pressed. */
async function open(context: QuickOpen = {}, on: Board = board()): Promise<void> {
  act(() => void window.__quickOpen?.(context, on));
  await settle();
  told = engine.calls.length;
}

let rev = 0;
/** The board changing while the panel's up, as the engine tells it. */
async function push(on: Board): Promise<void> {
  rev += 1;
  act(() => engine.emit('board', { rev, full: { ...on, rev } }));
  await settle();
}

const box = () => document.querySelector<HTMLTextAreaElement>('.ca-quick-input textarea')!;
/** The rows listed, by their keys. */
const rows = () => Array.from(document.querySelectorAll<HTMLElement>('.ca-quick-list [data-row]'), (el) => el.dataset.row);
/** What ⏎ does: the row selected, or the box's Start. */
const selected = () => document.querySelector<HTMLElement>('.ca-quick-list [data-row][aria-selected="true"], .ca-quick-go.is-active [data-row]')?.dataset.row ?? null;
/** The menu that's open, by what its filter says it finds. */
const menu = () => document.querySelector<HTMLInputElement>('.ca-picker-filter')?.placeholder ?? null;
/** Whether the agent menu's ← → step where it runs. */
const stepsPlace = () => !!document.querySelector('.ca-picker-foot .ca-kbds');
/** The project the panel lists, as the button at the list's head says it. */
const project = () => document.querySelector('.ca-quick-scope .ca-quick-project')?.textContent ?? null;
const inSendTo = () => box().placeholder === SEND_TO_PLACEHOLDER;
const folded = () => !!document.querySelector('.ca-quick-root.is-folded');

/** Types `text` into the box, in place of what it holds, as a keyboard would, the caret after it
 *  or at `caret`. */
async function write(text: string, caret = text.length): Promise<void> {
  const el = box();
  const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')?.set;
  act(() => {
    set?.call(el, text);
    el.setSelectionRange(caret, caret);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  });
  await settle();
}

/** Types `text` into the filter of the menu that's open. */
async function typeInMenu(text: string): Promise<void> {
  const el = document.querySelector<HTMLInputElement>('.ca-picker-filter')!;
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(el, text);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  });
  await settle();
}

/** Lets `ms` go by, for what waits on typing to pause. */
const pause = (ms: number) => act(() => new Promise<void>((resolve) => setTimeout(resolve, ms)));

/** A key pressed: whether something took it, and what the page then asked of the engine. */
async function key(chord: string): Promise<[boolean, string[]]> {
  const taken = press(chord).defaultPrevented;
  await settle();
  return [taken, did()];
}

const MENUS = { type: 'Type', project: 'Project', device: 'Machine', repo: 'Repo or worktree', worktree: 'Repo or worktree', agent: 'Account or model' };

describe.each(PLATFORMS)('the quick panel’s keys wherever the keyboard is in it, as %s presses them', (platform) => {
  it('lists what waits on you and a todo ready to start, the first selected and the keyboard in the box', async () => {
    setPlatform(platform);
    await panel();
    expect([rows(), selected(), document.activeElement === box(), project()]).toEqual([LISTED, KESTREL, true, 'All projects']);
  });

  it('opens from the usage bar on that account’s default model for this open alone', async () => {
    setPlatform(platform);
    const atlas = { ...OPTIONS.accounts[0], name: 'atlas', defaultModel: 'sonnet', models: [{ id: 'sonnet', label: 'Sonnet' }] };
    const agent = () => document.querySelector('.ca-quick-agent .ca-quick-chip > span')?.textContent;
    await panel({ options: { ...OPTIONS, accounts: [...OPTIONS.accounts, atlas], autoPicks: [first('northwind'), first('atlas')] } });
    expect(agent()).toBe('Auto');
    await write(PROMPT);
    act(() => void window.__quickFold?.());
    expect(folded()).toBe(true);
    await open({ account: 'atlas', laneId: SITE, prompt: '' });
    expect([agent(), document.querySelector('.ca-quick-agent .ca-quick-chip-detail')?.textContent]).toEqual(['atlas', 'Sonnet']);
    expect([box().value, document.activeElement === box()]).toEqual(['', true]);
    await key('Up');
    expect(box().value).toBe(PROMPT);
    await key('Cmd+Enter');
    expect(engine.sent('start_from_quick').at(-1)).toMatchObject({ spec: { laneId: SITE, account: 'atlas', model: null, effort: null } });
    await open();
    expect(agent()).toBe('Auto');
  });

  it('starts nothing on Auto in a project whose group has nobody who can start, and says so under the box', async () => {
    setPlatform(platform);
    const other = { ...OPTIONS.accounts[0], name: 'solo' };
    const options: StartOptions = { ...OPTIONS, accounts: [other, ...OPTIONS.accounts], groups: [{ name: 'sealed', strategy: 'usage', members: [{ account: 'northwind' }] }], projectDefaults: { Northwind: 'sealed' }, autoPicks: [first('solo'), first('northwind')] };
    await panel({ options, open: { project: 'Northwind' } });
    await write(PROMPT);
    expect(document.querySelector('.ca-quick-agent .ca-quick-chip > span')?.textContent).toBe('Auto');
    expect(document.body.textContent).toContain('No account in sealed can start a session now. Pick an account to start on that one.');
    await key('Cmd+Enter');
    expect(engine.sent('start_from_quick')).toEqual([]);
  });

  it('shows Auto’s and a routing group’s picked account and model in the bar, keeping the model as the bar tightens', async () => {
    setPlatform(platform);
    const ag = fx.startAccount({
      name: 'antigravity',
      harness: 'antigravity',
      places: [{ place: 'codealong', label: 'Codealong' }, { place: 'terminal', label: 'Terminal' }, { place: 'background', label: 'Background' }],
      chosen: 'codealong',
      defaultModel: 'gemini-4-neon-xhigh',
      models: [{ id: 'gemini-4-neon-xhigh', label: 'Gemini Neon (XHigh)' }],
    });
    const claude = fx.startAccount({
      name: 'claude-work2',
      places: [{ place: 'codealong', label: 'Codealong' }, { place: 'terminal', label: 'Terminal' }, { place: 'background', label: 'Background' }],
      chosen: 'codealong',
      defaultModel: 'opus[1m]',
      models: [{ id: 'opus[1m]', label: 'Opus 5.6 (1M context)' }],
    });
    const groups = [
      { name: 'personal', strategy: 'fallback' as const, members: [{ account: 'antigravity' }, { account: 'claude-work2' }], picks: [first('antigravity'), first('claude-work2')] },
      { name: 'authorized', strategy: 'fallback' as const, members: [{ account: 'claude-work2' }], picks: [first('claude-work2')] },
    ];
    const options: StartOptions = { accounts: [ag, claude], groups, autoGroup: 'personal', codexProjects: [], claudeModels: [] };
    await panel({ board: withMini(), devices: mini(), options });

    const bar = () => document.querySelector<HTMLElement>('.ca-quick-bar')!;
    const agent = () => document.querySelector('.ca-quick-agent .ca-quick-chip > span')?.textContent;
    const detail = () => document.querySelector('.ca-quick-agent .ca-quick-chip-detail')?.textContent;
    const picked = () => document.querySelector('.ca-quick-agent .ca-quick-chip-picked')?.textContent;
    const machinePick = () => chip('Machine')?.closest('.ca-quick-pick');

    // Auto (backed by the `personal` routing group) shows what it will pick, with the picked
    // account wrapped so tight layouts can drop it while keeping the model.
    expect([agent(), picked(), detail()]).toEqual(['Auto', 'antigravity · ', 'antigravity · Gemini Neon (XHigh)']);
    expect([chip('Machine')?.classList.contains('is-quiet'), machinePick()?.classList.contains('is-named')]).toEqual([true, false]);

    // Switching to a routing group shows its pick the same way.
    await key('Cmd+L');
    act(() => menuOption('authorized').click());
    await settle();
    expect([agent(), picked(), detail()]).toEqual(['authorized', 'claude-work2 · ', 'claude-work2 · Opus 5.6 1M']);

    // Picking a direct account renders its model with no picked-account prefix.
    await key('Cmd+L');
    act(() => menuOption('Opus 5.6 1M').click());
    await settle();
    expect([agent(), picked(), detail()]).toEqual(['claude-work2', undefined, 'Opus 5.6 1M']);

    // Switching to another machine marks its chip as named so it can shrink alongside repo/worktree.
    await key('Cmd+D');
    act(() => menuOption('Mac mini').click());
    await settle();
    expect([chip('Machine')?.classList.contains('is-quiet'), machinePick()?.classList.contains('is-named')]).toEqual([false, true]);

    // When the bar overflows at every earlier step, useOneLine steps up to data-tight="5".
    const el = bar();
    const origClient = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'clientWidth');
    const origScroll = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'scrollWidth');
    Object.defineProperty(el, 'clientWidth', { configurable: true, get: () => 678 });
    Object.defineProperty(el, 'scrollWidth', { configurable: true, get: () => (Number(el.dataset.tight) >= 4 ? 678 : 740) });
    try {
      await key('Cmd+L');
      act(() => menuOption('authorized').click());
      await settle();
      expect(el.dataset.tight).toBe('4');
      Object.defineProperty(el, 'scrollWidth', { configurable: true, get: () => 800 });
      await key('Cmd+L');
      act(() => menuOption('Auto').click());
      await settle();
      expect(el.dataset.tight).toBe('5');
    } finally {
      if (origClient) Object.defineProperty(el, 'clientWidth', origClient);
      else delete (el as unknown as Record<string, unknown>).clientWidth;
      if (origScroll) Object.defineProperty(el, 'scrollWidth', origScroll);
      else delete (el as unknown as Record<string, unknown>).scrollWidth;
    }
  });

  it('keeps an unavailable account selected and explains why it can’t start', async () => {
    setPlatform(platform);
    const unavailable = 'Install the command line in Settings › Accounts.';
    const atlas = fx.startAccount({ name: 'atlas', places: [], unavailable });
    await panel({ options: { ...OPTIONS, accounts: [...OPTIONS.accounts, atlas] }, open: { account: 'atlas', laneId: SITE, prompt: '' } });
    expect(document.querySelector('.ca-quick-agent .ca-quick-chip > span')?.textContent).toBe('atlas');
    expect([canStart(), underBox()]).toEqual([false, unavailable]);
    await write(PROMPT);
    expect(await key('Cmd+Enter')).toEqual([true, []]);
    expect(box().value).toBe(PROMPT);
  });

  it('lists a session begun in the last day after what waits, by the tests’ clock, and none begun before', async () => {
    setPlatform(platform);
    // Rowan and Alder are idle in Atlas's site: Rowan began an hour ago, Alder a day and an hour.
    const ROWAN = 'claude:atlas:rowan';
    const on = board();
    const begun = (key: string, title: string, ago: number) => fx.session({ key, title, startedAt: fx.NOW - ago, lastActivity: fx.NOW - ago });
    const site = { ...on.lanes[1], sessions: [...on.lanes[1].sessions, begun(ROWAN, 'Rowan', DAY / 24), begun('claude:atlas:alder', 'Alder', DAY + DAY / 24)] };
    await panel({ board: { ...on, lanes: [on.lanes[0], site] } });
    expect(rows()).toEqual([KESTREL, REVIEW, WREN, TODO, ROWAN]);
    expect(Array.from(document.querySelectorAll('.ca-quick-group'), (g) => g.getAttribute('aria-label'))).toEqual(['Needs you', 'Review requested', 'Your turn', 'Ready todos', 'Last 24 hours']);
  });

  it('lists PRs ready to merge under Ready to merge, apart from Review requested', async () => {
    setPlatform(platform);
    const MERGE = 'northwind/app#14';
    const on = board();
    const readyPr = fx.prItem({ repoSlug: 'northwind/app', number: 14, title: 'Ship Kestrel', project: 'Northwind', mine: true, state: 'approved', merge: 'clean', waitsToMerge: true });
    await panel({ board: { ...on, prs: [...on.prs, readyPr] } });
    expect(rows()).toEqual([KESTREL, REVIEW, MERGE, WREN, TODO]);
    expect(Array.from(document.querySelectorAll('.ca-quick-group'), (g) => g.getAttribute('aria-label'))).toEqual(['Needs you', 'Review requested', 'Ready to merge', 'Your turn', 'Ready todos']);
  });

  it('is put away by Escape, and by ⌘Q and ⌘H, which mean the app in front, with ⇧ held or not', async () => {
    setPlatform(platform);
    for (const chord of ['Esc', 'Cmd+Q', 'Cmd+H', 'Shift+Cmd+Q', 'Shift+Cmd+H']) {
      await panel();
      expect(await key(chord), chord).toEqual([true, [HIDE]]);
    }
  });

  it('opens each menu with its key, and puts it away with the same key or with Escape, the panel staying', async () => {
    setPlatform(platform);
    await panel({ board: withMini(), devices: mini() });
    for (const [chord, says] of [['Cmd+P', MENUS.project], ['Cmd+D', MENUS.device], ['Cmd+T', MENUS.repo], ['Cmd+B', MENUS.worktree], ['Cmd+L', MENUS.agent], ['Cmd+O', MENUS.agent]]) {
      expect([await key(chord), menu()], chord).toEqual([[true, []], says]);
      expect([await key(chord), menu()], chord).toEqual([[true, []], null]);
      await key(chord);
      expect([await key('Esc'), menu()], chord).toEqual([[true, []], null]);
    }
  });

  it('puts a menu away with Escape from anywhere in the panel, not only from the menu’s own filter, and the panel with the next', async () => {
    setPlatform(platform);
    await panel();
    await key('Cmd+T');
    act(() => (document.activeElement as HTMLElement).blur());
    expect([document.activeElement === document.body, menu()]).toEqual([true, MENUS.repo]);
    expect([await key('Esc'), menu()]).toEqual([[true, []], null]);
    expect(await key('Esc')).toEqual([true, [HIDE]]);
  });

  it('goes from one menu to another with the other’s key', async () => {
    setPlatform(platform);
    await panel();
    await key('Cmd+P');
    expect([await key('Cmd+T'), menu()]).toEqual([[true, []], MENUS.repo]);
    expect([await key('Cmd+L'), menu()]).toEqual([[true, []], MENUS.agent]);
  });

  it('leaves ⏎ and ⌘⏎ in a menu’s filter to the menu: they pick what its arrows selected, and start nothing', async () => {
    setPlatform(platform);
    /** The line of the menu its arrows are on. */
    const on = () => document.querySelector('.ca-picker-opt.is-on .ca-picker-title')?.textContent ?? null;
    for (const chord of ['Enter', 'Cmd+Enter', 'Shift+Cmd+Enter']) {
      await panel();
      await write(PROMPT);
      await key('Cmd+P');
      expect([document.activeElement === document.querySelector('.ca-picker-filter'), on()], chord).toEqual([true, 'All projects']);
      await key('Up');
      expect(on(), chord).toBe('Atlas');
      // The project is picked and the menu put away; the prompt is where it was, and no session started.
      expect([await key(chord), project(), menu(), box().value], chord).toEqual([[true, []], 'Atlas', null, PROMPT]);
    }
  });

  it('opens the agent menu for where it runs with ⌘O, and with it up ⌘O and ⌘L say which of the two its arrows step', async () => {
    setPlatform(platform);
    await panel();
    await key('Cmd+L');
    expect([menu(), stepsPlace()]).toEqual([MENUS.agent, false]);
    await key('Cmd+O');
    expect([menu(), stepsPlace()]).toEqual([MENUS.agent, true]);
    await key('Cmd+L');
    expect([menu(), stepsPlace()]).toEqual([MENUS.agent, false]);
    await key('Cmd+L');
    expect(menu()).toBeNull();
    await key('Cmd+O');
    expect([menu(), stepsPlace()]).toEqual([MENUS.agent, true]);
    await key('Cmd+O');
    expect(menu()).toBeNull();
  });

  it('leaves a menu’s key alone where there’s nothing for it to pick: no other machine, one place to run in, no repo', async () => {
    setPlatform(platform);
    const terminalOnly: StartOptions = { ...OPTIONS, accounts: [fx.startAccount({ name: 'northwind', places: [{ place: 'terminal', label: 'Terminal' }], chosen: 'terminal' })] };
    await panel({ options: terminalOnly });
    for (const chord of ['Cmd+D', 'Cmd+O']) expect([await key(chord), menu()], chord).toEqual([[false, []], null]);
    // General chat with no chats on the board yet has no repo, so no worktree to pick in one.
    await panel({ open: { chat: true } });
    expect([await key('Cmd+B'), menu()]).toEqual([[false, []], null]);
    expect([await key('Cmd+T'), menu()]).toEqual([[true, []], MENUS.repo]);
  });

  it('leaves a menu’s letter and a row’s number alone with ⌃ held as well as ⌘', async () => {
    setPlatform(platform);
    await panel({ board: withMini(), devices: mini() });
    for (const chord of ['Ctrl+Cmd+P', 'Ctrl+Cmd+D', 'Ctrl+Cmd+T', 'Ctrl+Cmd+L', 'Ctrl+Cmd+1']) expect([await key(chord), menu(), rows()], chord).toEqual([[false, []], null, LISTED]);
  });

  it('does a row with ⌘ and its number: a session shows in Codealong, a review in the waiting window, a todo gets a session ready', async () => {
    setPlatform(platform);
    await panel();
    expect(await key('Cmd+1')).toEqual([true, [HIDE, showSession(APP, KESTREL)]]);
    await panel();
    expect(await key('Cmd+2')).toEqual([true, [HIDE, answer(REVIEW)]]);
    await panel();
    expect(await key('Cmd+3')).toEqual([true, [HIDE, showSession(APP, WREN)]]);
    await panel();
    expect(await key('Cmd+4')).toEqual([true, []]);
    expect([rows(), selected(), box().value.split('\n')[0]]).toEqual([[], COMPOSE, 'Ship the login']);
    // Start has ⌘⏎, not a number, and there's no fifth row.
    await panel();
    expect([await key('Cmd+5'), await key('Cmd+9'), rows()]).toEqual([[false, []], [false, []], LISTED]);
  });

  it('switches project with ⌥⌘ and a digit, ⌥⌘0 going back to all of them, and takes a digit that has no project for itself', async () => {
    setPlatform(platform);
    await panel();
    expect([await key('Alt+Cmd+2'), project(), rows()]).toEqual([[true, []], 'Atlas', [CEDAR]]);
    expect([await key('Alt+Cmd+1'), project(), rows()]).toEqual([[true, []], 'Northwind', LISTED]);
    expect([await key('Alt+Cmd+9'), project()]).toEqual([[true, []], 'Northwind']);
    expect([await key('Alt+Cmd+0'), project()]).toEqual([[true, []], 'All projects']);
  });

  it('lists archived sessions in a search, or leaves them out, with ⇧⌘A, and leaves ⇧⌘A and ⌘A alone with nothing looked for', async () => {
    setPlatform(platform);
    const archived = () => document.querySelector<HTMLInputElement>('.ca-quick-archived input')?.checked ?? null;
    await panel();
    expect([await key('Shift+Cmd+A'), archived()]).toEqual([[false, []], null]);
    await write('kestrel');
    expect(archived()).toBe(false);
    expect([await key('Shift+Cmd+A'), archived()]).toEqual([[true, []], true]);
    expect([await key('Shift+Cmd+A'), archived()]).toEqual([[true, []], false]);
    expect([await key('Cmd+A'), archived()]).toEqual([[false, []], false]);
  });

  it('goes to Send to and back with ⌘F under a prompt, and leaves ⌘F alone under a word or two', async () => {
    setPlatform(platform);
    await panel();
    await write('kestrel');
    expect([await key('Cmd+F'), inSendTo()]).toEqual([[false, []], false]);
    await write(PROMPT);
    expect([rows(), selected()]).toEqual([['sendto'], COMPOSE]);
    expect([await key('Cmd+F'), inSendTo(), rows(), selected(), box().value]).toEqual([[true, []], true, [CEDAR, KESTREL, WREN], CEDAR, '']);
    expect([await key('Cmd+F'), inSendTo(), box().value]).toEqual([[true, []], false, PROMPT]);
    // ⇧⌘F is not Send to's.
    expect([await key('Shift+Cmd+F'), inSendTo()]).toEqual([[false, []], false]);
  });

  it('in Send to, goes back to the prompt with Escape, keeps the project menu’s key and puts the new session’s menus away with theirs', async () => {
    setPlatform(platform);
    await panel({ board: withMini(), devices: mini() });
    await write(PROMPT);
    await key('Cmd+F');
    for (const chord of ['Cmd+D', 'Cmd+T', 'Cmd+B', 'Cmd+L', 'Cmd+O']) expect([await key(chord), menu(), inSendTo()], chord).toEqual([[false, []], null, true]);
    expect([await key('Cmd+P'), menu()]).toEqual([[true, []], MENUS.project]);
    await key('Cmd+P');
    expect([await key('Esc'), inSendTo(), box().value]).toEqual([[true, []], false, PROMPT]);
  });

  it('offers a configured app in Runs in for one start, leaving the default and the next opening alone', async () => {
    setPlatform(platform);
    await panel();
    await key('Cmd+O');
    expect(atlasOption()).toBeUndefined();
    const on = atlasBoard();
    await panel({ board: on });
    await write(PROMPT);
    expect(await key('Cmd+Enter')).toEqual([true, [HIDE, start(PROMPT)]]);
    await open({}, on);
    await write(PROMPT);
    await key('Cmd+O');
    await key('Right');
    expect(destination()).toBe('Background');
    await key('Right');
    expect([destination(), atlasOption()?.getAttribute('aria-checked')]).toEqual(['Atlas Desktop', 'true']);
    expect(document.querySelector('.ca-picker-foot-note, .ca-quick-startmore')).toBeNull();
    await key('Left');
    expect(destination()).toBe('Background');
    await key('Right');
    await key('Cmd+O');
    await refocused();
    expect(document.activeElement === box()).toBe(true);
    engine.answer('start_in_app', () => Promise.reject('Start cancelled.'));
    const [, calls] = await key('Enter');
    expect(calls.slice(0, 2)).toEqual([HIDE, atlasStart()]);
    expect(calls.some((c) => c.startsWith('start_from_quick'))).toBe(false);
    expect([box().value, destination()]).toEqual([PROMPT, 'Atlas Desktop']);
    await open({ keep: true }, board());
    expect(underBox()).toContain('Atlas Desktop is no longer configured');
    expect(await key('Cmd+Enter')).toEqual([true, []]);
    await open({}, on);
    expect(destination()).toBeUndefined();
  });

  it('lets you pick the app before a compatible account and never falls back to a native start', async () => {
    setPlatform(platform);
    const options = { ...OPTIONS, accounts: ['northwind', 'atlas'].map((name) => fx.startAccount({ name, places: [{ place: 'terminal', label: 'Terminal' }], chosen: 'terminal' })) };
    await panel({ board: atlasBoard(['atlas']), options });
    await write(PROMPT);
    await key('Cmd+O');
    act(() => atlasOption()!.click());
    expect(document.querySelector('.ca-picker-foot')?.textContent).toContain('Choose atlas for Atlas Desktop.');
    await key('Cmd+O');
    expect(underBox()).toContain('Choose atlas for Atlas Desktop.');
    expect(await key('Cmd+Enter')).toEqual([true, []]);
    expect(box().value).toBe(PROMPT);
    await key('Cmd+L');
    act(() => menuOption('atlas').click());
    expect(destination()).toBe('Atlas Desktop');
    engine.answer('start_in_app', null);
    const [, calls] = await key('Cmd+Enter');
    expect(calls).toEqual([HIDE, atlasStart(APP, 'atlas')]);
  });

  it('carries the chosen model and effort to the app when started with a click', async () => {
    setPlatform(platform);
    const account = { ...OPTIONS.accounts[0], models: [{ id: 'sonnet', label: 'Sonnet' }], efforts: [{ id: 'high', label: 'High' }] };
    await panel({ board: atlasBoard(), options: { ...OPTIONS, accounts: [account] } });
    await write(PROMPT);
    await key('Cmd+L');
    act(() => atlasOption()!.click());
    act(() => footOption('High')!.click());
    act(() => menuOption('Sonnet').click());
    engine.answer('start_in_app', null);
    act(() => startButton().click());
    await settle();
    expect(did()).toEqual([HIDE, atlasStart(APP, 'northwind', 'sonnet', 'high')]);
  });

  it('keeps an app start text-only and in an existing local worktree', async () => {
    setPlatform(platform);
    const on = atlasBoard();
    const prompt = withAttachments(PROMPT, [{ kind: 'image', path: 'images/0123456789abcdef.png', name: 'window' }]);
    await panel({ board: on, open: { prompt } });
    await pickAtlas();
    expect(underBox()).toContain('Remove attachments');
    expect(underBox()).not.toContain('a file path');
    expect(await key('Cmd+Enter')).toEqual([true, []]);
    await panel({ board: withMini({ apps: on.apps }), devices: mini(), open: { laneId: MINI_APP } });
    await key('Cmd+O');
    expect(atlasOption()).toBeUndefined();
  });

  it('keeps New worktree pending until an existing checkout is picked for the app, regardless of the native default', async () => {
    setPlatform(platform);
    for (const chosen of ['terminal', 'claude-app'] as const) {
      const account = fx.startAccount({ name: 'northwind', chosen, worktree: true, places: [{ place: chosen, label: chosen }, { place: 'background', label: 'Background' }] });
      await panel({ board: atlasBoard(), options: { ...OPTIONS, accounts: [account] } });
      await write(PROMPT);
      await key('Cmd+O');
      act(() => footOption('Background')!.click());
      await key('Cmd+B');
      act(() => menuOption('New worktree').click());
      await pickAtlas();
      expect([underBox(), chipSays('Repo')], chosen).toEqual(['Choose an existing local worktree for Atlas Desktop.', 'app / new worktree']);
      expect(await key('Cmd+Enter'), chosen).toEqual([true, []]);
      expect([box().value, destination()]).toEqual([PROMPT, 'Atlas Desktop']);
      // An app works in the folder it's given, so the repo's one checkout is all there is to pick.
      await key('Cmd+B');
      expect(menuOption('New worktree'), chosen).toBeUndefined();
      act(() => menuOption('app / main').click());
      engine.answer('start_in_app', null);
      expect(await key('Cmd+Enter'), chosen).toEqual([true, [HIDE, atlasStart()]]);
    }
  });

  it('picks a free worktree for an app even when the usual destination isolates work on main', async () => {
    setPlatform(platform);
    const on = atlasBoard();
    const main = { ...on.lanes[0], reuse: 'open' as const };
    const spare = fx.lane({ id: '/r/northwind/app-spare', project: main.project, repo: main.repo, repoSlug: main.repoSlug, reuse: 'free' });
    const account = fx.startAccount({ name: 'northwind', places: [{ place: 'background', label: 'Background', isolatesIn: [main.path] }], chosen: 'background' });
    await panel({ board: { ...on, lanes: [main, spare] }, options: { ...OPTIONS, accounts: [account] } });
    await write(PROMPT);
    await pickAtlas();
    engine.answer('start_in_app', null);
    expect(await key('Cmd+Enter')).toEqual([true, [HIDE, atlasStart(spare.id)]]);
  });

  it('keeps ↑ for history in an empty prompt after picking an app', async () => {
    setPlatform(platform);
    await panel({ board: atlasBoard(), history: [PROMPT] });
    await pickAtlas();
    expect([await key('Up'), box().value]).toEqual([[true, []], PROMPT]);
  });

  it('keeps a delayed rejection out of another project and lets that opening start on its own', async () => {
    setPlatform(platform);
    const on = atlasBoard();
    await panel({ board: on });
    const requests: ((reason: string) => void)[] = [];
    engine.answer('start_in_app', () => new Promise<never>((_, reject) => requests.push(reject)));
    await write(PROMPT);
    await pickAtlas();
    await key('Cmd+Enter');
    await open({ project: 'Atlas', laneId: SITE }, on);
    await write('Fix the footer');
    await pickAtlas();
    await key('Cmd+Enter');
    expect(requests).toHaveLength(2);
    expect(box().value).toBe('');
    did();
    requests[0]('First declined');
    await settle();
    expect(box().value).toBe('');
    expect(did()).toEqual([]);
    requests[1]('Second declined');
    await settle();
    expect(box().value).toBe('Fix the footer');
  });

  it('starts a session on what’s typed with ⌘⏎, from the box and from anywhere else in the panel, with ⇧ held too', async () => {
    setPlatform(platform);
    for (const chord of ['Cmd+Enter', 'Shift+Cmd+Enter']) {
      await panel();
      await write(PROMPT);
      expect(await key(chord), `${chord} in the box`).toEqual([true, [HIDE, start(PROMPT)]]);
      await panel();
      await write(PROMPT);
      act(() => box().blur());
      expect(await key(chord), `${chord} elsewhere`).toEqual([true, [HIDE, start(PROMPT)]]);
    }
  });

  it('sends to the session selected with ⌘⏎ in Send to, from anywhere in the panel', async () => {
    setPlatform(platform);
    await panel();
    await write(PROMPT);
    await key('Cmd+F');
    act(() => box().blur());
    expect(await key('Cmd+Enter')).toEqual([true, [HIDE, send(CEDAR, PROMPT)]]);
  });

  it('goes to a view of the main window with the view’s chord, put away unless it holds a prompt', async () => {
    setPlatform(platform);
    const view = (id: string) => `show_main ${JSON.stringify({ reveal: { kind: 'view', view: id } })}`;
    await panel();
    expect([await key('Shift+Cmd+P'), menu()]).toEqual([[true, [HIDE, view('prs')]], null]);
    await panel();
    await write(PROMPT);
    expect([await key('Shift+Cmd+T'), menu()]).toEqual([[true, [view('todo')]], null]);
  });

  it('takes ⇧⌘D and ⇧⌘O as ⌘D and ⌘O where no calmer machine is offered', async () => {
    setPlatform(platform);
    await panel({ board: withMini(), devices: mini() });
    expect([await key('Shift+Cmd+D'), menu()]).toEqual([[true, []], MENUS.device]);
    expect([await key('Shift+Cmd+O'), menu(), stepsPlace()]).toEqual([[true, []], MENUS.agent, true]);
  });

  it('takes the calm machine offered while this one is strained with ⇧⌘D, Start then ⏎’s', async () => {
    setPlatform(platform);
    const calm = { level: 'calm', perCpu: 0.1, cpus: 10, memoryFree: 60, memoryShort: false } as const;
    await panel({ board: withMini({ load: { level: 'strained', perCpu: 9, cpus: 10, memoryFree: 5, memoryShort: true } }), devices: mini({ load: calm }) });
    const machine = () => chipSays('Machine');
    expect([machine(), !!document.querySelector('.ca-quick-calmer'), selected()]).toEqual(['This machine', true, KESTREL]);
    expect([await key('Shift+Cmd+D'), machine(), menu(), selected()]).toEqual([[true, []], 'Mac mini', null, COMPOSE]);
    expect(await key('Cmd+Enter')).toEqual([true, [HIDE, start('', MINI_APP)]]);
  });

  it('folded to its chip, is put away by Escape, ⌘Q and ⌘H and hears no other key of the panel’s', async () => {
    setPlatform(platform);
    for (const chord of ['Esc', 'Cmd+Q', 'Cmd+H']) {
      await panel();
      await write(PROMPT);
      act(() => void window.__quickFold?.());
      expect(folded()).toBe(true);
      for (const other of ['Cmd+P', 'Cmd+T', 'Cmd+1', 'Alt+Cmd+1']) expect([await key(other), menu(), project()], other).toEqual([[false, []], null, 'All projects']);
      expect(await key(chord), chord).toEqual([true, [HIDE]]);
    }
  });

  it('leaves every key to Switch to Codealong Dev? while it asks, Escape closing it and not the panel', async () => {
    setPlatform(platform);
    const asks = () => !!document.querySelector('.ca-devsetup');
    await panel({ open: { improve: { shots: [] } }, board: board({ improve: { project: 'Northwind', laneId: APP, installed: true } }) });
    expect(asks()).toBe(true);
    for (const chord of ['Cmd+P', 'Cmd+T', 'Cmd+1', 'Cmd+Q', 'Alt+Cmd+2']) expect([await key(chord), menu(), project()], chord).toEqual([[false, []], null, 'Northwind']);
    expect([(await key('Esc'))[1], asks()]).toEqual([[], false]);
    expect([await key('Cmd+P'), menu()]).toEqual([[true, []], MENUS.project]);
  });

  it('hears nothing while a key is still being composed', async () => {
    setPlatform(platform);
    await panel();
    for (const init of [{ key: 'Escape', code: 'Escape' }, { key: 'Enter', code: 'Enter' }, { key: 'ArrowDown', code: 'ArrowDown' }, { key: 'Tab', code: 'Tab' }]) {
      expect([type({ ...init, isComposing: true }).defaultPrevented, did(), selected()], init.key).toEqual([false, [], KESTREL]);
    }
  });

  it('waits, all but Escape, while a press is heard into the box, where ⏎ ends the press', async () => {
    setPlatform(platform);
    await panel({ board: board({ experimental: { boards: false, voice: true } }) });
    act(() => engine.emitTo('quick', 'talk', { id: 7, phase: 'listening', to: 'looking', text: 'fix the login', level: 0 }));
    expect([box().value, box().readOnly]).toEqual(['fix the login', true]);
    for (const chord of ['Cmd+P', 'Cmd+1', 'Alt+Cmd+1', 'Cmd+Enter', 'Down', 'Tab']) expect([await key(chord), menu(), selected(), project()], chord).toEqual([[chord === 'Cmd+Enter', chord === 'Cmd+Enter' ? ['talk {"on":false,"drop":null}'] : []], null, KESTREL, 'All projects']);
    expect(await key('Enter')).toEqual([true, ['talk {"on":false,"drop":null}']]);
    expect(await key('Esc')).toEqual([true, [HIDE]]);
  });
});

describe.each(PLATFORMS)('the quick panel’s keys in its box, as %s presses them', (platform) => {
  it('does the row selected with ⏎: a session shows in Codealong, with ⌥ it opens where it lives', async () => {
    setPlatform(platform);
    await panel();
    expect(await key('Enter')).toEqual([true, [HIDE, showSession(APP, KESTREL)]]);
    await panel();
    expect(await key('Alt+Enter')).toEqual([true, [HIDE, `open_from_bar ${JSON.stringify({ laneId: APP, targetId: `s|${KESTREL}|focus` })}`]]);
  });

  it('reviews a PR that waits on you with ⏎, and shows it in Codealong with ⌥⏎', async () => {
    setPlatform(platform);
    await panel();
    await key('Down');
    expect(selected()).toBe(REVIEW);
    expect(await key('Enter')).toEqual([true, [HIDE, answer(REVIEW)]]);
    await panel();
    await key('Down');
    expect(await key('Alt+Enter')).toEqual([true, [HIDE, `show_main ${JSON.stringify({ reveal: { kind: 'pr', key: REVIEW } })}`]]);
  });

  it('gets a session ready for a todo with ⏎, and shows the todo in Codealong with ⌥⏎', async () => {
    setPlatform(platform);
    await panel();
    for (let i = 0; i < 3; i++) await key('Down');
    expect(selected()).toBe(TODO);
    expect([await key('Enter'), rows(), selected(), box().value.split('\n')[0]]).toEqual([[true, []], [], COMPOSE, 'Ship the login']);
    // And ⏎ again starts it, for the todo, on the todo's prompt.
    const prompt = box().value;
    expect((await key('Enter'))[1]).toEqual([HIDE, `start_from_quick ${JSON.stringify({ spec: { laneId: APP, account: 'northwind', place: 'terminal', prompt, model: null, effort: null, worktree: false, todos: ['t1'] } })}`]);
    await panel();
    for (let i = 0; i < 3; i++) await key('Down');
    expect(await key('Alt+Enter')).toEqual([true, [HIDE, `show_main ${JSON.stringify({ reveal: { kind: 'todo', id: 't1' } })}`]]);
  });

  it('starts a prompt with ⏎, whatever else it could go to, and makes a new line with ⇧⏎', async () => {
    setPlatform(platform);
    await panel();
    await write(PROMPT);
    expect([rows(), selected()]).toEqual([['sendto'], COMPOSE]);
    expect(await key('Shift+Enter')).toEqual([false, []]);
    expect(await key('Enter')).toEqual([true, [HIDE, start(PROMPT)]]);
  });

  it('opens a session found with one click, but one that has only just come up under the pointer', async () => {
    setPlatform(platform);
    const row = () => document.querySelector<HTMLElement>(`[data-row="${CEDAR}"]`)!;
    const now = vi.spyOn(performance, 'now');
    try {
      await panel();
      now.mockReturnValue(10_000);
      await write('cedar');
      did();
      // The page has heard of no pointer on it, as when the window is resized under one.
      now.mockReturnValue(10_200);
      act(() => row().click());
      expect([did(), selected()]).toEqual([[], CEDAR]);
      await open();
      now.mockReturnValue(20_000);
      await write('cedar');
      now.mockReturnValue(20_600);
      act(() => row().click());
      expect(did()).toEqual([HIDE, showSession(SITE, CEDAR)]);
      // Each open lists its rows afresh, one that was there before it too.
      const kestrel = () => document.querySelector<HTMLElement>(`[data-row="${KESTREL}"]`)!;
      now.mockReturnValue(30_000);
      await open();
      now.mockReturnValue(40_000);
      await open();
      now.mockReturnValue(40_200);
      act(() => kestrel().click());
      expect([did(), selected()]).toEqual([[], KESTREL]);
    } finally {
      now.mockRestore();
    }
  });

  it('starts in the repo it opened on, wherever agents go to work while you write', async () => {
    setPlatform(platform);
    // The board with work last done in the app, or in the site.
    const last = (id: string) => board({ lanes: board().lanes.map((l) => ({ ...l, lastActivity: l.id === id ? fx.NOW : fx.NOW - DAY })) });
    await panel({ board: last(APP) });
    await write(PROMPT);
    await push(last(SITE));
    expect(chipSays('Repo')).toBe('app');
    // Nor does opening it again on what's written, as unfolding it does, move that.
    await open({ keep: true }, last(SITE));
    expect([box().value, chipSays('Repo')]).toEqual([PROMPT, 'app']);
    expect((await key('Enter'))[1]).toEqual([HIDE, start(PROMPT)]);
    // The next open starts where work is by then, with a prompt of its own too.
    await open({}, last(SITE));
    expect(chipSays('Repo')).toBe('site');
    await open({ prompt: PROMPT }, last(APP));
    expect([box().value, chipSays('Repo')]).toEqual([PROMPT, 'app']);
    // With only a picture in the box, it's still what was left there.
    await open({ prompt: withAttachments('', [{ kind: 'image', path: 'images/0123456789abcdef.png', name: 'window' }]) }, last(APP));
    await open({ keep: true }, last(SITE));
    expect([box().value, chipSays('Repo')]).toEqual(['', 'app']);
  });

  it('opens what a search of a word or two finds with ⏎, and starts it when nothing is found', async () => {
    setPlatform(platform);
    await panel();
    await write('ked');
    expect(selected()).toBe(COMPOSE);
    await write('cedar');
    expect(selected()).toBe(CEDAR);
    expect(await key('Enter')).toEqual([true, [HIDE, showSession(SITE, CEDAR)]]);
    await write('cedar');
    expect(await key('Cmd+Enter')).toEqual([true, [HIDE, start('cedar')]]);
  });

  it('keeps ⏎ where a search’s words put it as Jev answers, on the first found or on Start', async () => {
    setPlatform(platform);
    const on = board({ decisions: { default: 'jev', quick_panel: true, sessions: false, todos: false, pull_requests: false, prompts: false } });
    const login = ['one', 'two', 'three'].map((n, i) => fx.session({ key: `claude:atlas:${n}`, title: `Login page ${n}`, status: 'idle', lastActivity: fx.NOW - i * DAY, lastPromptAt: fx.NOW - i * DAY }));
    await panel({ board: { ...on, lanes: [on.lanes[0], { ...on.lanes[1], sessions: login }] } });
    engine.answer('route_quick', { action: 'find', actions: [['find', 0.9]], sessions: [{ id: login[2].key, p: 0.9 }], noSession: 0.1, lanes: [], repos: [], ownWorktree: 0, ownWorktreeAsked: 0, habit: { new: 0, of: 0 }, duplicate: null, model: 'jev', ms: 5, inputTokens: 1 });
    const found = () => rows().filter((k) => k?.startsWith('claude:'));
    await write('login page');
    expect([selected(), found()]).toEqual([login[0].key, login.map((x) => x.key)]);
    await pause(500);
    expect([selected(), found()]).toEqual([login[0].key, [login[0].key, login[2].key, login[1].key]]);
    // Nothing has these words: Jev's guess is there to pick, and ⏎ is still Start's.
    await write('auth migration');
    expect(selected()).toBe(COMPOSE);
    await pause(500);
    expect([rows()[0], selected()]).toEqual([`open:${login[2].key}`, COMPOSE]);
    expect(await key('Cmd+1')).toEqual([true, [HIDE, showSession(SITE, login[2].key)]]);
  });

  it('goes from Start to the rows under it with ↓ and back with ↑, and gives ⏎ back to Start as the pointer leaves them', async () => {
    setPlatform(platform);
    await panel();
    await write(PROMPT);
    expect([await key('Down'), selected()]).toEqual([[true, []], 'sendto']);
    expect([await key('Down'), selected()]).toEqual([[true, []], 'sendto']);
    expect([await key('Up'), selected()]).toEqual([[true, []], COMPOSE]);
    const row = document.querySelector<HTMLElement>('[data-row="sendto"]')!;
    act(() => void row.dispatchEvent(new MouseEvent('mousemove', { bubbles: true, screenX: 10, screenY: 15 })));
    act(() => void row.dispatchEvent(new MouseEvent('mousemove', { bubbles: true, screenX: 12, screenY: 16 })));
    expect(selected()).toBe('sendto');
    act(() => void row.dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: box() })));
    expect(selected()).toBe(COMPOSE);
  });

  it('keeps an incognito prompt from everyone: nobody to send it to, nothing asked of Jev, and Start says so', async () => {
    setPlatform(platform);
    await panel({ board: board({ decisions: { default: 'jev', quick_panel: true, sessions: false, todos: false, pull_requests: false, prompts: false } }) });
    act(() => document.querySelector<HTMLButtonElement>('.ca-quick-incognito')!.click());
    await write(PROMPT);
    await pause(500);
    expect([rows(), startButton().textContent?.startsWith('Start incognito'), !!document.querySelector('.ca-quick-box.ca-incognitobox')]).toEqual([[], true, true]);
    expect(underBox()).toBe('Kept apart from your other sessions, so there’s no one else to send it to.');
    expect([engine.sent('route_quick').length, await key('Cmd+F'), inSendTo()]).toEqual([0, [false, []], false]);
    await key('Enter');
    expect(engine.sent('start_from_quick').at(-1)).toMatchObject({ spec: { prompt: PROMPT, incognito: true } });
  });

  it('shows what’s attached over the words, as a session’s box does', async () => {
    setPlatform(platform);
    await panel();
    await open({ prompt: 'The totals don’t line up\n\n![image](images/0123456789abcdef.png)' });
    expect(box().value).toBe('The totals don’t line up');
    const strip = document.querySelector('.ca-quick-attached')!;
    expect(strip.compareDocumentPosition(box()) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('says beside Start whether you go to the session as it starts, where nothing of its own opens', async () => {
    setPlatform(platform);
    const caret = () => document.querySelector<HTMLButtonElement>('.ca-quick-startmore');
    const how = () => Array.from(document.querySelectorAll<HTMLElement>('.ca-quick-startmenu [role=menuitemradio]'));
    const picked = () => how().find((l) => l.getAttribute('aria-checked') === 'true')?.querySelector('.ca-menu-label > span')?.textContent ?? null;
    // A terminal comes forward by itself.
    await panel();
    expect(caret()).toBeNull();
    await panel({ options: { ...OPTIONS, accounts: OPTIONS.accounts.map((a) => ({ ...a, chosen: 'background' as const })) } });
    engine.answer('keep_show_started', null);
    await write(PROMPT);
    act(() => caret()!.click());
    expect([picked(), document.activeElement === how()[0]]).toEqual(['Stay where you are', true]);
    // The keyboard is the menu's while it's open: ↓ and ⏎ pick there, not the rows behind it.
    did();
    expect([await key('Down'), document.activeElement === how()[1], selected()]).toEqual([[true, []], true, COMPOSE]);
    expect([await key('Enter'), how()]).toEqual([[true, ['keep_show_started {"on":true}']], []]);
    await refocused();
    expect([document.activeElement === box(), box().value]).toEqual([true, PROMPT]);
    act(() => caret()!.click());
    expect(picked()).toBe('Go to it in Codealong');
    // Escape puts it away and nothing else, and so does another menu's key.
    expect([await key('Esc'), how(), menu()]).toEqual([[true, []], [], null]);
    await refocused();
    act(() => caret()!.click());
    expect([await key('Cmd+T'), how(), menu()]).toEqual([[true, []], [], MENUS.repo]);
  });

  it('says the project it lists at the head of the list, which changes it and goes back to all of them', async () => {
    setPlatform(platform);
    await panel();
    const press = (selector: string) => act(() => document.querySelector<HTMLButtonElement>(selector)!.click());
    const all = '.ca-quick-scope-all';
    expect([project(), document.querySelector(all)]).toEqual(['All projects', null]);
    press('.ca-quick-scope .ca-quick-project');
    expect(menu()).toBe(MENUS.project);
    act(() => menuOption('Atlas').click());
    expect([project(), menu(), rows()]).toEqual(['Atlas', null, [CEDAR]]);
    press(all);
    expect([project(), rows()]).toEqual(['All projects', LISTED]);
    // From the repo menu too, which is where a session starts and not what's listed.
    await key('Cmd+T');
    expect([await key('Cmd+P'), menu(), document.querySelectorAll('.ca-picker').length]).toEqual([[true, []], MENUS.project, 1]);
    act(() => menuOption('Atlas').click());
    expect([project(), menu()]).toEqual(['Atlas', null]);
    // It stays by a note that there's no skill of the project's by that name.
    await open({ project: 'Atlas' });
    await write('/zebra');
    expect([rows(), project()]).toEqual([[], 'Atlas']);
  });

  it('keeps the list to a type of thing picked at its head, for this open alone, what ⏎ does still going by the words', async () => {
    setPlatform(platform);
    await panel();
    const type = () => document.querySelector('.ca-quick-scope .ca-quick-types')?.textContent ?? null;
    const offered = () => Array.from(document.querySelectorAll('.ca-picker-opt'), (el) => el.textContent);
    const pick = async (label: string) => {
      await key('Cmd+S');
      act(() => menuOption(label).click());
      await refocused();
    };
    expect(type()).toBe('Everything');
    act(() => document.querySelector<HTMLButtonElement>('.ca-quick-types')!.click());
    // Only what there's any of.
    expect([menu(), offered()]).toEqual([MENUS.type, ['Everything', 'Sessions3', 'PRs1', 'Todos1']]);
    expect([await key('Cmd+S'), menu()]).toEqual([[true, []], null]);
    await pick('Todos');
    expect([type(), rows(), selected(), document.activeElement === box()]).toEqual(['Todos', [TODO], TODO, true]);
    await write('login');
    expect([rows(), selected()]).toEqual([[TODO], TODO]);
    // A prompt is still a prompt, and what narrows the list is still there to undo.
    await write(PROMPT);
    expect([rows(), selected(), type()]).toEqual([[], COMPOSE, 'Todos']);
    // Escape goes back to everything before it puts the panel away.
    expect([await key('Esc'), type(), box().value]).toEqual([[true, []], 'Everything', PROMPT]);
    await write('');
    expect(rows()).toEqual(LISTED);
    await pick('Sessions');
    expect(rows()).toEqual([KESTREL, WREN, CEDAR]);
    // The × goes back a step at a time: to everything, then to all projects.
    await key('Alt+Cmd+1');
    expect([type(), project(), rows()]).toEqual(['Sessions', 'Northwind', [KESTREL, WREN]]);
    const wider = () => act(() => document.querySelector<HTMLButtonElement>('.ca-quick-scope-all')!.click());
    wider();
    expect([type(), project()]).toEqual(['Everything', 'Northwind']);
    wider();
    expect(project()).toBe('All projects');
    await pick('PRs');
    expect(rows()).toEqual([REVIEW]);
    await open();
    expect([type(), rows()]).toEqual(['Everything', LISTED]);
    // Send to lists what a prompt can go to, whatever the list kept to.
    await write(PROMPT);
    await key('Cmd+F');
    expect([inSendTo(), type()]).toEqual([true, null]);
  });

  it('offers a prompt to every bot in a list of bots, ⏎ still starting it', async () => {
    setPlatform(platform);
    const bots = [fx.bot({ id: 'b-triage', slug: 'triage', name: 'Triage', project: 'Northwind' }), fx.bot({ id: 'b-notes', slug: 'notes', name: 'Notes', project: 'Atlas' })];
    await panel({ board: board({ bots }) });
    await write(PROMPT);
    expect(rows()).toEqual(['sendto']);
    await key('Cmd+S');
    act(() => menuOption('Bots').click());
    await refocused();
    expect([rows().sort(), selected()]).toEqual([['bot-handoff:b-notes', 'bot-handoff:b-triage'], COMPOSE]);
  });

  it('finds every bot in a list of bots, whatever else what’s typed finds', async () => {
    setPlatform(platform);
    const ROUND = 'claude:northwind:round';
    const keeper = { id: 'b-keeper', slug: 'keeper', name: 'Login keeper' };
    const [app, site] = board().lanes;
    // Named by what's typed, each of these is a closer match than the bot's own session is.
    const closer = Array.from({ length: 45 }, (_, i) => fx.session({ key: `claude:northwind:login-${i}`, title: `Login ${i}`, status: 'idle' }));
    const on = board({
      lanes: [{ ...app, sessions: [...closer, fx.session({ key: ROUND, title: 'Nightly round', status: 'idle', bot: { ...keeper, n: 1, current: true } as never })] }, site],
      bots: [fx.bot({ ...keeper, project: 'Northwind', session: ROUND }), ...['a', 'b', 'c', 'd', 'e', 'f'].map((x) => fx.bot({ id: `b-${x}`, slug: x, name: `Login ${x}`, project: 'Northwind' }))],
    });
    await panel({ board: on });
    await key('Cmd+S');
    act(() => menuOption('Bots').click());
    await write('login');
    expect(rows().sort()).toEqual(['bot:b-a', 'bot:b-b', 'bot:b-c', 'bot:b-d', 'bot:b-e', 'bot:b-f', ROUND]);
  });

  it('puts the panel away on the first Escape once a todo picked from a list of todos has set up a start', async () => {
    setPlatform(platform);
    await panel();
    await key('Cmd+S');
    act(() => menuOption('Todos').click());
    await refocused();
    await key('Enter');
    expect([selected(), document.querySelector('.ca-quick-todo') !== null, document.querySelector('.ca-quick-types')]).toEqual([COMPOSE, true, null]);
    // Nothing's listed for a type to narrow.
    expect([await key('Cmd+S'), menu()]).toEqual([[false, []], null]);
    expect(await key('Esc')).toEqual([true, [HIDE]]);
  });

  it('starts a type’s list from its first row, wherever the last was scrolled to', async () => {
    setPlatform(platform);
    await panel();
    const shown: (string | undefined)[] = [];
    Element.prototype.scrollIntoView = function (this: HTMLElement) {
      shown.push(this.dataset?.row);
    };
    act(() => void document.querySelector('.ca-quick-list')!.dispatchEvent(new WheelEvent('wheel', { bubbles: true, deltaY: 400 })));
    await key('Cmd+S');
    shown.length = 0;
    act(() => menuOption('Todos').click());
    await refocused();
    expect(shown).toContain(TODO);
  });

  it('finds and shows a schedule, a dashboard and a board, which a type lists all of', async () => {
    setPlatform(platform);
    engine.answer('dashboards_list', [{ id: 'd-1', name: 'Release health', project: 'Atlas', pinned: false, updatedAt: fx.NOW, sections: 1, flagged: 0, stale: 0 }]);
    engine.answer('boards_list', [{ id: 'b-1', name: 'Release week', project: 'Northwind', rule: null, added: [], removed: [] }]);
    const schedules = [{ ...blankSchedule(APP), id: 'x-1', name: 'Release notes', whenWords: 'Fridays at 16:00', runs: [], asked: 0, nextAt: fx.NOW + DAY }];
    const on = board({ schedules, experimental: { boards: true, voice: false, dashboards: true } as Board['experimental'] });
    const shows = (reveal: object) => [HIDE, `show_main ${JSON.stringify({ reveal })}`];
    await panel({ board: on });
    await write('release');
    expect([rows(), selected()]).toEqual([['schedule:x-1', 'dashboard:d-1', 'board:b-1'], 'schedule:x-1']);
    expect(await key('Enter')).toEqual([true, shows({ kind: 'schedule', id: 'x-1' })]);
    await open({}, on);
    await key('Cmd+S');
    act(() => menuOption('Dashboards').click());
    expect(rows()).toEqual(['dashboard:d-1']);
    expect(await key('Cmd+1')).toEqual([true, shows({ kind: 'dashboard', id: 'd-1', project: 'Atlas' })]);
    await open({}, on);
    await key('Cmd+S');
    act(() => menuOption('Boards').click());
    expect(await key('Cmd+1')).toEqual([true, shows({ kind: 'board', board: 'b-1', project: 'Northwind', layout: 'canvas' })]);
  });

  it('picks the repo and the worktree in it from one menu, its line there saying the worktree and its chip only off main', async () => {
    setPlatform(platform);
    const on = board();
    const app = { ...on.lanes[0], reuse: 'open' as const };
    const tree = (name: string, reuse?: 'free') => fx.lane({ id: `/r/northwind/${name}`, project: app.project, repo: app.repo, repoSlug: app.repoSlug, callsign: name, branch: name, origin: 'other', reuse });
    const account = fx.startAccount({ name: 'northwind', places: [{ place: 'terminal', label: 'Ghostty' }], chosen: 'terminal', worktree: true });
    await panel({ board: { ...on, lanes: [app, tree('spare', 'free'), ...on.lanes.slice(1)] }, options: { ...OPTIONS, accounts: [account] } });
    const offered = () => Array.from(document.querySelectorAll('.ca-picker-list .ca-picker-opt'), (el) => `${el.classList.contains('is-under') ? '- ' : ''}${el.querySelector('.ca-picker-title')!.textContent}`);
    const highlighted = () => document.querySelector('.ca-picker-opt.is-on .ca-picker-title')?.textContent;
    const specs = () => engine.sent('start_from_quick').map((a) => a.spec as { laneId: string; worktree: boolean });
    engine.answer('start_from_quick', null);
    // Work is under way on main, so it starts in the spare, which the chip says and the menu opens on.
    expect(chipSays('Repo')).toBe('app / spare');
    await key('Cmd+T');
    expect([offered().slice(0, 4), highlighted()]).toEqual([['app / spare', '- main', '- New worktree', '- spare'], 'spare']);
    // Its line is where it starts already, so picking that changes nothing.
    act(() => menuOption('app / spare').click());
    expect([chipSays('Repo'), menu()]).toEqual(['app / spare', null]);
    await key('Cmd+T');
    act(() => menuOption('main').click());
    expect([chipSays('Repo'), chip('Repo')!.title.split('\n')[0]]).toEqual(['app', 'app, in Northwind']);
    // On main the repo's worktrees are folded, and ⌘B lists them, from the menu that's up too.
    await key('Cmd+T');
    expect([offered().some((o) => o.startsWith('- ')), highlighted()]).toEqual([false, 'app / main']);
    await key('Cmd+B');
    expect([offered().slice(0, 4), highlighted(), document.activeElement === document.querySelector('.ca-picker-filter')]).toEqual([['app / main', '- main', '- New worktree', '- spare'], 'main', true]);
    // So is main, picked over the spare that new work would go in.
    act(() => menuOption('app / main').click());
    expect(chipSays('Repo')).toBe('app');
    await key('Cmd+B');
    expect([await key('Cmd+B'), menu()]).toEqual([[true, []], null]);
    // A new worktree of another repo, in one go, and that repo by itself is its main checkout again.
    await key('Cmd+T');
    await typeInMenu('site new');
    await key('Enter');
    expect([chipSays('Repo'), project()]).toEqual(['site / new worktree', 'All projects']);
    await key('Cmd+T');
    act(() => menuOption('site / new worktree').click());
    expect(chipSays('Repo')).toBe('site / new worktree');
    await write(PROMPT);
    await key('Cmd+Enter');
    await open({}, { ...on, lanes: [app, ...on.lanes.slice(1)] });
    await write(PROMPT);
    await key('Cmd+T');
    await typeInMenu('site');
    await key('Enter');
    expect(chipSays('Repo')).toBe('site');
    await key('Cmd+Enter');
    const site = on.lanes.find((l) => l.repo === 'site')!.id;
    expect(specs()).toMatchObject([{ laneId: site, worktree: true }, { laneId: site, worktree: false }]);
    // What was typed in the menu goes with it.
    await key('Cmd+T');
    await typeInMenu('zz');
    expect(offered()).toEqual([]);
    await key('Esc');
    await key('Cmd+T');
    expect(offered()).toContain('site / main');
  });

  it('lists every project’s repos in the repo menu, on General chat too, and goes to the project of the one picked for this open alone', async () => {
    setPlatform(platform);
    await panel();
    await open({ project: 'Atlas' });
    await key('Cmd+T');
    const offered = () => Array.from(document.querySelectorAll('.ca-picker-title'), (el) => el.textContent);
    // Atlas's own, then the way to the rest.
    expect(offered().slice(0, 2)).toEqual(['site / main', '1 more, in your other projects']);
    act(() => menuOption('1 more, in your other projects').click());
    act(() => menuOption('app').click());
    expect([project(), chipSays('Repo'), menu()]).toEqual(['Northwind', 'app', null]);
    await open({ chat: true }, board());
    expect(project()).toBe('General chat');
    await key('Cmd+T');
    expect(offered().slice(0, 2).sort()).toEqual(['app', 'site']);
    act(() => menuOption('site').click());
    expect([project(), chipSays('Repo')]).toEqual(['Atlas', 'site']);
    await open({}, board());
    expect(project()).toBe('All projects');
  });

  it('answers the session selected in the waiting window with ⇥, reviews a PR there, and leaves ⇥ alone on any other row', async () => {
    setPlatform(platform);
    await panel();
    expect(await key('Tab')).toEqual([true, [HIDE, answer(KESTREL)]]);
    await panel();
    await key('Down');
    expect(await key('Tab')).toEqual([true, [HIDE, answer(REVIEW)]]);
    await panel();
    for (let i = 0; i < 3; i++) await key('Down');
    expect([await key('Tab'), selected()]).toEqual([[false, []], TODO]);
    // ⇧⇥ moves the focus back, as anywhere.
    await panel();
    expect(await key('Shift+Tab')).toEqual([false, []]);
  });

  it('finishes a skill’s name with ⇥ or ⏎ on its row, ⏎ then Start’s', async () => {
    setPlatform(platform);
    const deploy: Skill = { name: 'deploy', description: 'Ships what’s merged', typed: true, byModel: false, written: { claude: '/deploy' }, uses: 0, lastUsed: 0 };
    // In a repo of its own: a list of skills is kept a while by the folders it's of (useSkills.ts).
    const tools = fx.lane({ id: '/r/northwind/tools', project: 'Northwind', repo: 'tools', repoSlug: 'northwind/tools', origin: 'main' });
    for (const chord of ['Tab', 'Enter']) {
      for (const app of [false, true]) {
        await panel({ board: { ...(app ? atlasBoard() : board()), lanes: [tools] }, skills: { folder: tools.path, skills: [deploy] } });
        if (app && chord === 'Tab') await pickAtlas();
        await write('/dep');
        if (app && chord === 'Enter') await pickAtlas();
        expect([rows().length, selected() === rows()[0]], chord).toEqual([1, true]);
        expect([await key(chord), box().value, selected()], chord).toEqual([[true, []], '/deploy ', COMPOSE]);
      }
    }
  });

  it('moves through the rows with ↓ and ↑, stopping at the last, and leaves the arrows alone with ⇧, ⌥ or ⌘ held', async () => {
    setPlatform(platform);
    await panel();
    const walked = [];
    for (let i = 0; i < 4; i++) walked.push([(await key('Down'))[0], selected()]);
    expect(walked).toEqual([[true, REVIEW], [true, WREN], [true, TODO], [true, TODO]]);
    expect([await key('Up'), selected()]).toEqual([[true, []], WREN]);
    for (const chord of ['Shift+Down', 'Alt+Down', 'Cmd+Down', 'Shift+Up', 'Alt+Up', 'Cmd+Up']) expect([await key(chord), selected()], chord).toEqual([[false, []], WREN]);
  });

  it('moves through the rows with ⌃N and ⌃P where text fields have them: on macOS', async () => {
    setPlatform(platform);
    await panel();
    const mac = platform === 'mac';
    expect([await key('Ctrl+N'), selected()]).toEqual([[mac, []], mac ? REVIEW : KESTREL]);
    await key('Down');
    expect([await key('Ctrl+P'), selected()]).toEqual([[mac, []], REVIEW]);
    // With ⌘ too it's no text field's key.
    expect([await key('Ctrl+Cmd+N'), selected()]).toEqual([[false, []], REVIEW]);
  });

  it('brings back earlier prompts with ↑ in the empty box, ↓ going forward again to the empty box', async () => {
    setPlatform(platform);
    await panel({ history: ['the second prompt', 'the first prompt'] });
    expect([await key('Up'), box().value]).toEqual([[true, []], 'the second prompt']);
    expect([await key('Up'), box().value]).toEqual([[true, []], 'the first prompt']);
    // Nothing earlier than the first.
    expect([await key('Up'), box().value]).toEqual([[true, []], 'the first prompt']);
    expect([await key('Down'), box().value]).toEqual([[true, []], 'the second prompt']);
    expect([await key('Down'), box().value, selected()]).toEqual([[true, []], '', KESTREL]);
    // From the empty box again ↓ is the list's.
    expect([await key('Down'), box().value, selected()]).toEqual([[true, []], '', REVIEW]);
    // And so is ↑, from a row further down.
    expect([await key('Up'), box().value, selected()]).toEqual([[true, []], '', KESTREL]);
  });

  it('brings nothing back with ⇧, ⌥ or ⌘ held, nor into a box that has something attached', async () => {
    setPlatform(platform);
    const history = ['the second prompt', 'the first prompt'];
    await panel({ history });
    for (const chord of ['Shift+Up', 'Alt+Up', 'Cmd+Up']) expect([await key(chord), box().value], chord).toEqual([[false, []], '']);
    // A picture attached and nothing written is a prompt all the same: ↑ is the list's.
    await panel({ history, open: { prompt: withAttachments('', [{ kind: 'image', path: 'images/0123456789abcdef.png', name: 'window' }]) } });
    expect([box().value, document.querySelectorAll('.ca-quick-attached img').length]).toEqual(['', 1]);
    expect([await key('Up'), box().value]).toEqual([[true, []], '']);
  });

  it('leaves the arrows to the list once what ↑ brought back is changed', async () => {
    setPlatform(platform);
    await panel({ history: ['the second prompt', 'the first prompt'] });
    await key('Up');
    await write('the second prompt, changed');
    expect([await key('Up'), box().value]).toEqual([[true, []], 'the second prompt, changed']);
  });

  it('brings back the draft you left with ↑, then the prompts before it, the empty box saying only what it’s for', async () => {
    setPlatform(platform);
    await panel({ history: ['the first prompt'] });
    await write('a draft left unsent');
    await key('Esc');
    await open();
    expect([box().value, box().placeholder]).toEqual(['', QUICK_PLACEHOLDER]);
    expect([await key('Up'), box().value]).toEqual([[true, []], 'a draft left unsent']);
    expect([await key('Up'), box().value]).toEqual([[true, []], 'the first prompt']);
  });

  it('brings back a draft written over Improve Codealong’s pictures with them, in Codealong’s source, and puts the panel’s own place back as ↓ leaves it', async () => {
    setPlatform(platform);
    const source = board({ improve: { project: 'Atlas', laneId: SITE } });
    const pictures = () => document.querySelectorAll('.ca-quick-attached img').length;
    const repo = () => chipSays('Repo');
    await panel({ open: { improve: { shots: [{ kind: 'image', path: 'images/window.png', name: 'window.png' }] } }, board: source });
    expect([project(), repo(), pictures()]).toEqual(['Atlas', 'site', 1]);
    await write('make the bar a little wider');
    await key('Esc');
    await open({}, source);
    expect([project(), repo(), pictures(), box().value]).toEqual(['All projects', 'app', 0, '']);
    expect([await key('Up'), box().value, project(), repo(), pictures()]).toEqual([[true, []], 'make the bar a little wider', 'Atlas', 'site', 1]);
    expect([await key('Down'), box().value, project(), repo(), pictures()]).toEqual([[true, []], '', 'All projects', 'app', 0]);
  });

  it('leaves ↑ and ↓ to the caret within a prompt of several lines, and moves through the rows from its first and last', async () => {
    setPlatform(platform);
    await panel();
    await write('one line of it\nand another');
    expect([await key('Up'), selected()]).toEqual([[false, []], COMPOSE]);
    expect([await key('Down'), selected()]).toEqual([[true, []], 'sendto']);
    await write('one line of it\nand another', 0);
    expect((await key('Down'))[0]).toBe(false);
    expect((await key('Up'))[0]).toBe(true);
  });

  it('in Send to, moves through the sessions with the arrows, sends with ⏎ and shows the session with ⌥⏎', async () => {
    setPlatform(platform);
    const sendTo = async () => {
      await panel();
      await write(PROMPT);
      await key('Cmd+F');
    };
    await sendTo();
    expect([await key('Down'), selected()]).toEqual([[true, []], KESTREL]);
    expect([await key('Up'), selected()]).toEqual([[true, []], CEDAR]);
    // Never back through earlier prompts, from the first row and an empty box.
    expect([await key('Up'), selected(), box().value]).toEqual([[true, []], CEDAR, '']);
    for (const chord of ['Shift+Down', 'Alt+Down', 'Cmd+Down']) expect([await key(chord), selected()], chord).toEqual([[false, []], CEDAR]);
    const mac = platform === 'mac';
    expect([await key('Ctrl+N'), selected()]).toEqual([[mac, []], mac ? KESTREL : CEDAR]);
    expect([await key('Ctrl+P'), selected()]).toEqual([[mac, []], CEDAR]);
    expect(await key('Enter')).toEqual([true, [HIDE, send(CEDAR, PROMPT)]]);
    await sendTo();
    expect(await key('Alt+Enter')).toEqual([true, [HIDE, showSession(SITE, CEDAR)]]);
    await sendTo();
    expect(await key('Cmd+Enter')).toEqual([true, [HIDE, send(CEDAR, PROMPT)]]);
    // ⇧⏎ makes no new line there, and sends nothing.
    await sendTo();
    expect([await key('Shift+Enter'), inSendTo()]).toEqual([[true, []], true]);
    // A session that waits on you is shown, to answer, rather than sent to.
    await sendTo();
    await key('Down');
    expect(await key('Enter')).toEqual([true, [HIDE, showSession(APP, KESTREL)]]);
  });

  it('in Send to, keeps the session the pointer picked as it leaves the list, for ⏎ to send to', async () => {
    setPlatform(platform);
    await panel();
    await write(PROMPT);
    await key('Cmd+F');
    const row = document.querySelector<HTMLElement>(`[data-row="${WREN}"]`)!;
    for (const at of [10, 12]) act(() => void row.dispatchEvent(new MouseEvent('mousemove', { bubbles: true, screenX: at, screenY: 15 })));
    expect(selected()).toBe(WREN);
    act(() => void row.dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: box() })));
    expect(selected()).toBe(WREN);
    expect(await key('Enter')).toEqual([true, [HIDE, send(WREN, PROMPT)]]);
  });

  it('in Send to, goes back to the prompt with ⌫ in the empty box, and answers the session selected with ⇥', async () => {
    setPlatform(platform);
    await panel();
    await write(PROMPT);
    await key('Cmd+F');
    await write('ked');
    expect([await key('Backspace'), inSendTo()]).toEqual([[false, []], true]);
    await write('');
    expect([await key('Shift+Backspace'), inSendTo()]).toEqual([[false, []], true]);
    expect([await key('Backspace'), inSendTo(), box().value]).toEqual([[true, []], false, PROMPT]);
    await key('Cmd+F');
    expect(await key('Tab')).toEqual([true, [HIDE, answer(CEDAR)]]);
  });

  it('starts a prompt with ⏎ however sure Jev is that a session should have it, which its number sends it to and ⇥ answers', async () => {
    setPlatform(platform);
    const suggested = async () => {
      await panel({ board: board({ decisions: { default: 'jev', quick_panel: true, sessions: false, todos: false, pull_requests: false, prompts: false } }) });
      engine.answer('route_quick', { action: 'send', actions: [['send', 0.9]], sessions: [{ id: WREN, p: 0.9 }], noSession: 0.1, lanes: [], repos: [], ownWorktree: 0, ownWorktreeAsked: 0, habit: { new: 0, of: 0 }, duplicate: null, model: 'jev', ms: 5, inputTokens: 1 });
      await write(PROMPT);
      // Once typing has paused, what's typed goes to Jev.
      await pause(500);
      await settle();
      told = engine.calls.length;
    };
    await suggested();
    expect([rows(), selected()]).toEqual([[`send:${WREN}`, 'sendto'], COMPOSE]);
    expect(await key('Enter')).toEqual([true, [HIDE, start(PROMPT)]]);
    await suggested();
    expect(await key('Cmd+1')).toEqual([true, [HIDE, send(WREN, PROMPT)]]);
    await suggested();
    await key('Down');
    expect(await key('Enter')).toEqual([true, [HIDE, send(WREN, PROMPT)]]);
    await suggested();
    await key('Down');
    expect(await key('Alt+Enter')).toEqual([true, [HIDE, showSession(APP, WREN)]]);
    await suggested();
    await key('Down');
    expect(await key('Tab')).toEqual([true, [HIDE, answer(WREN)]]);
  });

  it('resolves checkout isolation per suggested repo through useQuickRouting when only the runner-up isolates', async () => {
    setPlatform(platform);
    const APP_WT = '/r/northwind/app-wt';
    const SITE_WT = '/r/atlas/site-wt';
    const twoRepoBoard = board({
      decisions: { default: 'jev', quick_panel: true, sessions: false, todos: false, pull_requests: false, prompts: false },
      projects: [
        { name: 'Northwind', lanes: 2, repos: [{ name: 'app', lanes: 2, folder: false }] },
        { name: 'Atlas', lanes: 2, repos: [{ name: 'site', lanes: 2, folder: false }] },
      ],
      lanes: [
        fx.lane({ id: APP, path: APP, project: 'Northwind', repo: 'app', repoSlug: 'northwind/app', origin: 'main', reuse: 'open', sessions: [fx.session({ key: KESTREL, title: 'Kestrel', status: 'working', live: true, pid: 4242 })] }),
        fx.lane({ id: APP_WT, path: APP_WT, project: 'Northwind', repo: 'app', repoSlug: 'northwind/app', origin: 'script', reuse: 'free', sessions: [] }),
        fx.lane({ id: SITE, path: SITE, project: 'Atlas', repo: 'site', repoSlug: 'atlas/site', origin: 'main', reuse: 'open', sessions: [fx.session({ key: CEDAR, title: 'Cedar', status: 'working', live: true, pid: 4243 })] }),
        fx.lane({ id: SITE_WT, path: SITE_WT, project: 'Atlas', repo: 'site', repoSlug: 'atlas/site', origin: 'script', reuse: 'free', sessions: [] }),
      ],
      todos: [],
      prs: [],
    });
    const options: StartOptions = {
      accounts: [
        fx.startAccount({ name: 'personal', places: [{ place: 'terminal', label: 'Terminal' }], chosen: 'terminal' }),
        fx.startAccount({ name: 'work', places: [{ place: 'claude-app', label: 'Claude app', isolatesIn: [APP, SITE] }], chosen: 'claude-app' }),
      ],
      groups: [
        { name: 'personal-group', strategy: 'usage', members: [{ account: 'personal' }], picks: [first('personal')] },
        { name: 'work-group', strategy: 'usage', members: [{ account: 'work' }], picks: [first('work')] },
      ],
      autoPicks: [first('personal'), first('work')],
      codexProjects: [],
      claudeModels: [],
    };
    const routeAnswer = {
      action: 'start',
      actions: [['start', 0.95]],
      sessions: [],
      noSession: 1,
      lanes: [
        { id: APP, p: 0.6 },
        { id: SITE, p: 0.4 },
      ],
      repos: [
        { id: 'Northwind/app', p: 0.6 },
        { id: 'Atlas/site', p: 0.4 },
      ],
      ownWorktree: 0,
      ownWorktreeAsked: 0,
      habit: { new: 0, of: 0 },
      duplicate: null,
      projectAgents: {
        Northwind: [{ account: 'personal-group', model: null, p: 0.9 }],
        Atlas: [{ account: 'work-group', model: null, p: 0.9 }],
      },
      // What the engine brings each down to (route/agents.rs).
      starts: { Northwind: { account: 'personal', pickedBy: 'personal-group' }, Atlas: { account: 'work', pickedBy: 'work-group' } },
      model: 'jev',
      ms: 5,
      inputTokens: 1,
    };
    const openRouted = async () => {
      await panel({ open: { project: 'All projects' }, board: twoRepoBoard, options });
      engine.answer('route_quick', routeAnswer);
      await write(PROMPT);
      await pause(500);
      await settle();
      told = engine.calls.length;
    };
    await openRouted();
    // Top suggestion (Northwind/app on non-isolating `personal`) starts in its free worktree
    // APP_WT (left out, as the box's Start is that one); runner-up (Atlas/site on isolating `work`)
    // must start in its main checkout SITE rather than SITE_WT.
    expect(rows()).toContain(`start:${SITE}`);
    expect(rows()).not.toContain(`start:${SITE_WT}`);
    expect(await key('Enter')).toEqual([
      true,
      [HIDE, `start_from_quick ${JSON.stringify({ spec: { laneId: APP_WT, account: 'personal', place: 'terminal', prompt: PROMPT, model: null, effort: null, worktree: false, todos: [], pickedBy: 'auto' } })}`],
    ]);
    await openRouted();
    const runnerIdx = rows().indexOf(`start:${SITE}`);
    expect(runnerIdx).toBeGreaterThanOrEqual(0);
    // Select the runner-up row and press Enter to verify it launches in SITE on `work` (claude-app).
    for (let i = 0; i <= runnerIdx; i++) await key('Down');
    expect(selected()).toBe(`start:${SITE}`);
    expect(await key('Enter')).toEqual([
      true,
      [HIDE, `start_from_quick ${JSON.stringify({ spec: { laneId: SITE, account: 'work', place: 'claude-app', prompt: PROMPT, model: null, effort: null, worktree: false, todos: [], pickedBy: 'work-group' } })}`],
    ]);
  });

  it('keeps a suggested start to what its project’s group can start, and leaves out one nobody there can', async () => {
    setPlatform(platform);
    const APP_WT = '/r/northwind/app-wt';
    const SITE_WT = '/r/atlas/site-wt';
    const twoRepoBoard = board({
      decisions: { default: 'jev', quick_panel: true, sessions: false, todos: false, pull_requests: false, prompts: false },
      projects: [
        { name: 'Northwind', lanes: 2, repos: [{ name: 'app', lanes: 2, folder: false }] },
        { name: 'Atlas', lanes: 2, repos: [{ name: 'site', lanes: 2, folder: false }] },
      ],
      lanes: [
        fx.lane({ id: APP, path: APP, project: 'Northwind', repo: 'app', repoSlug: 'northwind/app', origin: 'main', reuse: 'open', sessions: [fx.session({ key: KESTREL, title: 'Kestrel', status: 'working', live: true, pid: 4242 })] }),
        fx.lane({ id: APP_WT, path: APP_WT, project: 'Northwind', repo: 'app', repoSlug: 'northwind/app', origin: 'script', reuse: 'free', sessions: [] }),
        fx.lane({ id: SITE, path: SITE, project: 'Atlas', repo: 'site', repoSlug: 'atlas/site', origin: 'main', reuse: 'open', sessions: [fx.session({ key: CEDAR, title: 'Cedar', status: 'working', live: true, pid: 4243 })] }),
        fx.lane({ id: SITE_WT, path: SITE_WT, project: 'Atlas', repo: 'site', repoSlug: 'atlas/site', origin: 'script', reuse: 'free', sessions: [] }),
      ],
      todos: [],
      prs: [],
    });
    const terminal = [{ place: 'terminal' as const, label: 'Terminal' }];
    const personal = fx.startAccount({ name: 'personal', places: terminal, chosen: 'terminal' });
    const work = fx.startAccount({ name: 'work', places: terminal, chosen: 'terminal', models: [] });
    /** Northwind goes by the personal account's group, and Atlas by the work account's, with who can start. */
    const options = (over: Partial<StartOptions> = {}, atlas: AutoPick[] = []): StartOptions => ({
      accounts: [personal, work],
      groups: [
        { name: 'personal-group', strategy: 'usage', members: [{ account: 'personal' }], picks: [first('personal')] },
        { name: 'work-group', strategy: 'usage', members: [{ account: 'work' }], picks: atlas },
      ],
      projectDefaults: { Northwind: 'personal-group', Atlas: 'work-group' },
      autoPicks: [first('personal'), first('work')],
      codexProjects: [],
      claudeModels: [],
      ...over,
    });
    const routeAnswer = {
      action: 'start',
      actions: [['start', 0.95]],
      sessions: [],
      noSession: 1,
      lanes: [
        { id: APP, p: 0.6 },
        { id: SITE, p: 0.4 },
      ],
      repos: [
        { id: 'Northwind/app', p: 0.6 },
        { id: 'Atlas/site', p: 0.4 },
      ],
      ownWorktree: 0,
      ownWorktreeAsked: 0,
      habit: { new: 0, of: 0 },
      duplicate: null,
      model: 'jev',
      ms: 5,
      inputTokens: 1,
    };
    const suggested = async (o: StartOptions, starts: NonNullable<Route['starts']> = {}) => {
      await panel({ open: { project: 'All projects' }, board: twoRepoBoard, options: o });
      engine.answer('route_quick', { ...routeAnswer, starts });
      await write(PROMPT);
      await pause(500);
      await settle();
      return rows().filter((r) => r?.startsWith('start:'));
    };
    // The box is on Auto in Northwind, which its Start is for. Atlas's group has nobody who can start, so
    // a start there would have a row that did nothing.
    expect(await suggested(options())).toEqual([]);
    // Nor does the one account that starts here, which the box came to by itself, stand in for it.
    expect(await suggested(options({ accounts: [personal, { ...work, places: [] }] }))).toEqual([]);
    // And where the box's own project goes by that group too, nothing there has anyone to start it.
    expect(await suggested(options({ projectDefaults: { Northwind: 'work-group', Atlas: 'work-group' } }))).toEqual([]);

    // With someone, it's that group's, which the start says: for an agent the box can't start on too
    // (the account lists no models here), rather than the box's own account under the other's name.
    const named: NonNullable<Route['starts']> = { Atlas: { account: 'work', model: 'opus', pickedBy: 'office' } };
    for (const starts of [{}, named]) {
      const [row] = await suggested(options({}, [first('work')]), starts);
      expect(row).toBeDefined();
      for (let i = 0; i <= rows().indexOf(row); i++) await key('Down');
      expect(selected()).toBe(row);
      await key('Enter');
      expect(engine.sent('start_from_quick').at(-1)).toMatchObject({ spec: { account: 'work', model: null, pickedBy: 'auto' } });
    }
  });

  it('set to listen, starts listening with ⏎ or ⌘⏎, makes a new line with ⇧⏎ and has no list to move through', async () => {
    setPlatform(platform);
    // With no chats on the board, its session starts where a new one would: in the app.
    const listen = (prompt: string) => `listen_now ${JSON.stringify({ meeting: null, lane: APP, ask: { mic: true, system: true, apps: [], role: 'notes', prompt, start: false } })}`;
    for (const chord of ['Enter', 'Cmd+Enter']) {
      await panel({ open: { listen: true } });
      await write('the weekly sync');
      expect(rows()).toEqual([]);
      for (const other of ['Down', 'Up', 'Tab', 'Shift+Enter']) expect(await key(other), other).toEqual([false, []]);
      expect(await key(chord), chord).toEqual([true, [HIDE, listen('the weekly sync')]]);
    }
    // From elsewhere in the panel ⌘⏎ does too, and ⌘L, ⌘D and ⌘O have no menu to open.
    await panel({ open: { listen: true }, board: withMini(), devices: mini() });
    for (const chord of ['Cmd+L', 'Cmd+D', 'Cmd+O']) expect([await key(chord), menu()], chord).toEqual([[false, []], null]);
    expect([await key('Cmd+T'), menu()]).toEqual([[true, []], MENUS.repo]);
    await key('Cmd+T');
    act(() => box().blur());
    expect(await key('Cmd+Enter')).toEqual([true, [HIDE, listen('')]]);
  });

  it('shows Send to and lets ⌘F enter the picker when archived results are on and the project’s only recipient is archived, even on an unrelated prompt', async () => {
    setPlatform(platform);
    const ARCHIVED_ONLY = 'claude:northwind:archived-auth';
    const ARCHIVED_HELPER = 'claude:northwind:archived-helper';
    const archivedLane = fx.lane({ id: APP, project: 'Northwind', repo: 'app', repoSlug: 'northwind/app', origin: 'main', path: APP, sessions: [] });
    const recipient = {
      lane: archivedLane,
      session: fx.session({ key: ARCHIVED_ONLY, id: 'archived-auth', account: 'northwind', title: 'Refactor auth', archived: true, live: false, status: 'idle', lastActivity: fx.NOW - DAY, lastPromptAt: fx.NOW - DAY }),
    };
    const helper = {
      lane: archivedLane,
      session: fx.session({ key: ARCHIVED_HELPER, id: 'archived-helper', account: 'northwind', title: 'Background helper', archived: true, live: false, status: 'idle', helper: { parent: 'boss', yours: false }, lastActivity: fx.NOW - DAY, lastPromptAt: fx.NOW - DAY }),
    };
    const archivedOnlyBoard = board({
      lanes: [
        fx.lane({ id: APP, project: 'Northwind', repo: 'app', repoSlug: 'northwind/app', origin: 'main', path: APP, sessions: [] }),
        fx.lane({ id: SITE, project: 'Atlas', repo: 'site', repoSlug: 'atlas/site', origin: 'main', path: SITE, sessions: [] }),
      ],
      archivedCounts: { Northwind: 2 },
      archivedRev: 1,
    });
    const stubArchived = (entries: (typeof recipient)[]) => {
      engine.answer('archived_sessions', (args: { query?: { sendable?: boolean; query?: string; limit?: number } }) => {
        const q = args.query ?? {};
        let list = q.sendable ? entries.filter((e) => !((e.session.helper && !e.session.helper.yours) || e.session.headless)) : entries;
        if (q.query) {
          const toks = q.query.toLowerCase().split(/\s+/).filter(Boolean);
          list = list.filter((e) => toks.every((t) => e.session.title.toLowerCase().includes(t)));
        }
        const limit = q.limit ?? 50;
        return { items: list.slice(0, limit), total: list.length };
      });
    };

    // 1. With one eligible archived recipient + one unattended archived helper in Northwind,
    //    enabling archived results (⇧⌘A) on a prompt unrelated to "Refactor auth" exposes Send to
    //    (count 1) and lets ⌘F enter the picker showing "Refactor auth".
    await panel({ board: archivedOnlyBoard });
    stubArchived([recipient, helper]);
    await write('please fix the flaky checkout test');
    // Archived results off: no live recipient in Northwind, so Send to is hidden and ⌘F is ignored.
    expect(rows()).not.toContain('sendto');
    expect(await key('Cmd+F')).toEqual([false, []]);
    // Enable archived results: Send to appears for the eligible archived recipient, and ⌘F opens it.
    await key('Shift+Cmd+A');
    await settle();
    expect(rows()).toContain('sendto');
    expect(document.querySelector('[data-row="sendto"]')?.textContent).toContain('1');
    expect(await key('Cmd+F')).toEqual([true, []]);
    await settle();
    expect(box().placeholder).toBe(SEND_TO_PLACEHOLDER);
    expect(rows()).toContain(ARCHIVED_ONLY);
    expect(rows()).not.toContain(ARCHIVED_HELPER);

    // 2. When the project's only archived session is an unattended helper, Send to stays hidden.
    await panel({ board: archivedOnlyBoard });
    stubArchived([helper]);
    await write('please fix the flaky checkout test');
    await key('Shift+Cmd+A');
    await settle();
    expect(rows()).not.toContain('sendto');
    expect(await key('Cmd+F')).toEqual([false, []]);
  });

  it('keeps explicit app destination, empty searches, and Improve without source from routing Enter to an unintended default bot', async () => {
    setPlatform(platform);
    const botItem = {
      id: 'b-nw',
      slug: 'nw-coord',
      name: 'Northwind Coord',
      emoji: '🤖',
      prompt: 'Coordinate.',
      folder: APP,
      account: 'northwind',
      freshAfter: '',
      quiet: true,
      paused: false,
      may: { start: true, send: true, wake: false },
      createdAt: 1,
      updatedAt: 100,
      n: 1,
      notes: '',
      past: [],
      triggers: [],
      runs: [],
      waiting: 0,
      starting: false,
      asks: [],
      carried: [],
      attached: [],
      project: 'Northwind',
    };
    const withDefaultBot = (over: Partial<Board> = {}) => {
      const base = board(over);
      return {
        ...base,
        bots: [botItem],
        projects: base.projects.map((p) => (p.name === 'Northwind' ? { ...p, defaultBot: 'b-nw' } : p)),
      };
    };

    // 1. Explicit Runs-in app destination keeps COMPOSE active and Enter calls start_in_app, never send_to_bot.
    const appBoard = withDefaultBot({ apps: { ...board().apps, sessionTarget: { name: 'Atlas Desktop', accounts: ['northwind'] } } });
    await panel({ board: appBoard, open: { project: 'Northwind' } });
    await write(PROMPT);
    await pickAtlas();
    expect(selected()).toBe(COMPOSE);
    engine.answer('start_in_app', null);
    const [, appCalls] = await key('Enter');
    expect(appCalls).toEqual([HIDE, atlasStart()]);

    // 2. Words that find nothing start a session, whatever Jev takes them for, and never go to the bot.
    const jevBoard = withDefaultBot({ decisions: { ...board().decisions, quick_panel: true } });
    engine.answer('route_quick', {
      action: 'find',
      actions: [['find', 0.9]],
      sessions: [],
      noSession: 0.9,
      lanes: [{ id: APP, p: 0.8 }],
      repos: [{ id: 'Northwind/app', p: 0.8 }],
      ownWorktree: 0,
      ownWorktreeAsked: 0,
      habit: { new: 0, of: 0 },
      duplicate: null,
      model: 'jev',
      ms: 10,
      inputTokens: 100,
    });
    await panel({ board: jevBoard, open: { project: 'Northwind' } });
    await write('completely unmatched query text');
    await pause(400);
    expect(selected()).not.toBe('bot-handoff:b-nw');
    const [, searchCalls] = await key('Enter');
    expect(searchCalls.some((c) => c.startsWith('send_to_bot'))).toBe(false);

    // 3. Improve Codealong with no source project does not offer stored project's default bot or send screenshots there.
    await panel({ board: withDefaultBot() });
    await key('Alt+Cmd+1'); // persist Northwind in localStorage as the stored project
    expect(project()).toBe('Northwind');
    await open({ improve: { shots: [{ kind: 'image', path: 'images/window.png', name: 'window.png' }] } }, withDefaultBot());
    await write('fix the spacing here');
    expect(rows()).not.toContain('bot-handoff:b-nw');
    const [, impCalls] = await key('Enter');
    expect(impCalls.some((c) => c.startsWith('send_to_bot'))).toBe(false);

    // 4. Start starts a session of its own, which reports to nobody: the bot is under the box, with
    // what it answers on, and while ⏎ is its row's the box's settings stand back.
    const own = withDefaultBot();
    await panel({ board: own, open: { project: 'Northwind' } });
    await write(PROMPT);
    const stoodBack = () => !!document.querySelector('.ca-quick-bar.is-aside');
    const botRowEl = () => document.querySelector<HTMLElement>('[data-row="bot-handoff:b-nw"]')!;
    expect([startButton().textContent?.startsWith('Start'), /under/i.test(startButton().textContent ?? ''), rows()[0], selected(), stoodBack()]).toEqual([true, false, 'bot-handoff:b-nw', COMPOSE, false]);
    expect(botRowEl().querySelector('.ca-quick-row-where')?.textContent).toBe('northwind');
    await key('Down');
    expect([selected(), stoodBack()]).toEqual(['bot-handoff:b-nw', true]);
    await key('Up');
    expect([selected(), stoodBack()]).toEqual([COMPOSE, false]);
    engine.answer('start_from_quick', { key: 'claude:northwind:own1', live: true });
    const [, ownCalls] = await key('Enter');
    const ownSpec = JSON.parse(ownCalls.find((c) => c.startsWith('start_from_quick '))!.slice('start_from_quick '.length)).spec;
    expect([ownSpec.from, ownSpec.helper, ownSpec.report]).toEqual([undefined, undefined, undefined]);

    // 5. Typing @ completes a bot handle with Tab and sends the stripped prompt via send_to_bot on Enter.
    engine.answer('send_to_bot', { message: 'Sent.', opened: false });
    await panel({ board: withDefaultBot() });
    await write('@nw');
    expect(rows()[0]).toBe('mention:b-nw');
    await key('Tab');
    expect(box().value).toBe('@nw-coord ');
    await write('@nw-coord tighten the button spacing');
    expect(rows()[0]).toBe('bot-mention:b-nw');
    expect(stoodBack()).toBe(true);
    const [, mentionCalls] = await key('Enter');
    expect(mentionCalls).toContain(`send_to_bot ${JSON.stringify({ id: 'b-nw', text: 'tighten the button spacing', now: false })}`);

    // 6. An ambiguous shared slug or disconnected linked bot keeps the mention blocked so Enter
    // and Tab never fall through to the project's default bot, open a session, or start a session.
    const localRel = { ...botItem, id: 'b-rel-here', slug: 'release', name: 'Release captain', session: KESTREL };
    const miniRel = { ...botItem, id: `@${MINI}:b-rel-mini`, slug: 'release', name: 'Release captain' };
    const offOps = { ...botItem, id: '@offdev:b-ops', slug: 'ops', name: 'Ops', session: KESTREL };
    const linkedBoard = {
      ...withDefaultBot({ devices: { ...DEVICES_OFF, enabled: true } }),
      bots: [botItem, localRel],
    };
    const linkedDevs = fx.devicesView({
      devices: [
        fx.deviceView({ short: MINI, name: 'Mac mini', online: true, remoteControl: true, delegation: true }),
        fx.deviceView({ short: 'offdev', name: 'Studio', online: false, remoteControl: true, delegation: true }),
      ],
      bots: [miniRel, offOps],
    });
    await panel({ board: linkedBoard, devices: linkedDevs, open: { project: 'Northwind' } });
    // Shared bare slug `@release`: blocked row leads; Enter and Tab send, open, and start nothing.
    await write('@release Draft the notes');
    expect(rows()[0]).toBe('bot-mention-blocked:release');
    expect(selected()).toBe('bot-mention-blocked:release');
    const [, ambigCalls] = await key('Enter');
    expect(ambigCalls.some((c) => c.startsWith('send_to_bot') || c.startsWith('start_from_quick'))).toBe(false);
    const [, ambigTab] = await key('Tab');
    expect(ambigTab.some((c) => c.startsWith('show_waiting') || c.startsWith('show_main'))).toBe(false);
    // Disconnected linked Mac bot `@ops`: blocked row leads; Enter and Tab send, open, and start nothing.
    await write('@ops Restart staging');
    expect(rows()[0]).toBe('bot-mention-blocked:@offdev:b-ops');
    expect(selected()).toBe('bot-mention-blocked:@offdev:b-ops');
    const [, offlineCalls] = await key('Enter');
    expect(offlineCalls.some((c) => c.startsWith('send_to_bot') || c.startsWith('start_from_quick'))).toBe(false);
    const [, offlineTab] = await key('Tab');
    expect(offlineTab.some((c) => c.startsWith('show_waiting') || c.startsWith('show_main'))).toBe(false);
  });
});
