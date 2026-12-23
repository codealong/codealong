// @vitest-environment jsdom
// The panel of a session, or a bot, on another Mac of yours while nothing reaches it: what shows of
// its conversation, the box that keeps what you write, and what waits for the Mac (src/away.ts).
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import { readDraft, writeDraft } from '../drafts';
import * as fx from '../testing/fixtures';
import type { BotConversation, BotItem, DeviceView, Session, TranscriptItem, TranscriptPage } from '../types';
import { BotPanel } from './BotFace';
import { SessionPanel, type SessionPanelProps } from './SessionPanel';

const MIN = 60_000;
let root: Root | null = null;
let el: HTMLElement;

beforeEach(() => {
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
  engine.answer('device_start_options', () => ({ accounts: [], codexProjects: [], claudeModels: [] }));
  engine.answer('session_way', () => ({ kind: 'typed', app: 'Ghostty' }));
  engine.answer('session_stream', () => null);
  el = document.body.appendChild(document.createElement('div'));
});
afterEach(() => {
  if (root) act(() => root!.unmount());
  root = null;
  el.remove();
});

const mini = (over: Partial<DeviceView> = {}) => fx.deviceView({ short: 'mini', name: 'Mac mini', remoteControl: true, delegation: true, lastSeen: fx.NOW - 2 * MIN, ...over });
const HERE = { online: true };
const GONE = {};
const OFF = { cutOff: 'tailnet' as const };
const FORGOT = { online: true, linkedBack: false };

let n = 0;
/** A session on the Mac mini, with a key of its own: what's read of one is kept by its key. */
const remote = (over: Partial<Session> = {}): Session => fx.session({ key: `@mini:claude:claude:away-${++n}`, account: 'claude', status: 'idle', live: true, title: 'Checkout retry', excerpt: 'The retry waits for the lock now.', statusSince: fx.NOW - 5 * MIN, lastActivity: fx.NOW - 5 * MIN, ...over });

function show(session: Session, device: DeviceView, over: Partial<SessionPanelProps> = {}, now = fx.NOW) {
  const lane = fx.lane({ id: '@mini:/r/app', path: '/r/app', device: { short: 'mini', name: device.name, color: device.color, online: device.online && device.linkedBack, lastSeen: device.lastSeen }, sessions: [session] });
  root ??= createRoot(el);
  act(() => root!.render(<SessionPanel lane={lane} session={session} apps={fx.board().apps} now={now} onOpen={() => {}} device={device} {...over} />));
}

const said = (cursor: number, text: string, kind: TranscriptItem['kind'] = 'agent'): TranscriptItem => ({ at: fx.NOW - 10 * MIN + cursor, kind, text, failed: false, cursor, n: 0 });
const page = (over: Partial<TranscriptPage> = {}): TranscriptPage => ({ items: [said(100, 'Fix the retry', 'you'), said(110, 'The lock is taken twice.')], before: 50, after: 120, ...over });
const UNREACHED = 'Mac mini isn’t connected; it was last seen 2m ago.';
const unread = () => {
  throw UNREACHED;
};

const thread = () => el.querySelector<HTMLElement>('.ca-thread');
const line = () => el.querySelector('.ca-thread-away-line')?.textContent ?? null;
const means = () => el.querySelector('.ca-thread-away > p')?.textContent ?? null;
const box = () => el.querySelector<HTMLTextAreaElement>('.ca-composer-field textarea')!;
const send = () => el.querySelector<HTMLButtonElement>('.ca-composer-send')!;
const note = () => el.querySelector('.ca-composer-note')?.textContent ?? null;
const write = (text: string) =>
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(box(), text);
    box().dispatchEvent(new Event('input', { bubbles: true }));
  });

describe('the conversation of a session on a Mac that’s away', () => {
  it('ends on its last words and a quiet line, with no error, where it was never read here', async () => {
    engine.answer('session_page', unread);
    const s = remote();
    show(s, mini(GONE));
    await settle();
    expect(thread()?.classList).toContain('is-away');
    expect(thread()?.textContent).toContain('The retry waits for the lock now.');
    expect(line()).toBe('Mac mini went away 2m ago');
    expect(means()).toBe('The rest of the conversation shows as soon as it’s back.');
    expect(el.querySelector('.ca-thread-away')?.getAttribute('role')).toBe('status');
    expect(el.querySelector('[role=alert]')).toBeNull();
    expect(el.textContent).not.toMatch(/couldn’t read|isn’t connected/);
    // The time goes on being right while it stands there.
    show(s, mini(GONE), {}, fx.NOW + 3 * MIN);
    expect(line()).toBe('Mac mini went away 5m ago');
  });

  it('is the line alone where it has no last words', async () => {
    engine.answer('session_page', unread);
    show(remote({ excerpt: undefined }), mini({ lastSeen: null }));
    await settle();
    expect(line()).toBe('Mac mini is away');
    expect(means()).toBe('The conversation shows as soon as it’s back.');
  });

  it('shows the page this Mac kept of it, saying where the rest is, and doesn’t ask for that', async () => {
    const asked: unknown[] = [];
    engine.answer('session_page', (a: Record<string, unknown>) => {
      asked.push(a.before ?? null);
      return page();
    });
    show(remote(), mini(GONE));
    await settle();
    await settle();
    expect(thread()?.textContent).toContain('The lock is taken twice.');
    expect(el.querySelector('.ca-thread-start')?.textContent).toBe('Earlier messages are on Mac mini');
    expect(line()).toBe('Mac mini went away 2m ago');
    expect(means()).toBeNull();
    expect(asked).toEqual([null]);
  });

  it('keeps what was read as the Mac goes, freezes it at work, and reads on once it’s back', async () => {
    engine.answer('session_page', () => page({ before: null }));
    engine.answer('session_newer', () => ({ items: [], before: null, after: 120 }));
    const s = remote({ status: 'working', statusSince: fx.NOW - MIN });
    show(s, mini(HERE));
    await settle();
    expect(line()).toBeNull();
    engine.answer('session_newer', unread);
    show(s, mini(GONE));
    await settle();
    expect(thread()?.textContent).toContain('The lock is taken twice.');
    expect(means()).toBe('The session was working then, and may still be.');
    expect(el.querySelector('.ca-thread .ca-activity, .ca-thread-working')).toBeNull();
    // Nothing the board has of it changed: only that it's there again.
    engine.answer('session_newer', () => ({ items: [said(130, 'Released once now.')], before: null, after: 140 }));
    show(s, mini(HERE));
    await settle();
    await settle();
    expect(line()).toBeNull();
    expect(thread()?.textContent).toContain('Released once now.');
    // It ends on the box from then on, so what comes in above doesn't move it.
    expect(thread()?.classList).toContain('is-away');
  });

  it('takes the page kept here where the read under way failed as the Mac went', async () => {
    let fail!: (why: string) => void;
    engine.answer('session_page', () => new Promise((_, reject) => (fail = reject)));
    const s = remote();
    show(s, mini(HERE));
    await settle();
    engine.answer('session_page', () => page());
    show(s, mini(GONE));
    await act(async () => fail(UNREACHED));
    await settle();
    await settle();
    expect(thread()?.textContent).toContain('The lock is taken twice.');
    expect(el.querySelector('[role=alert]')).toBeNull();
  });

  it('says so where it’s this Mac that’s off, or was unlinked there, with the way to Devices', async () => {
    engine.answer('session_page', unread);
    engine.answer('show_main', () => null);
    const s = remote();
    show(s, mini(OFF));
    await settle();
    expect([line(), means()]).toEqual(['This Mac isn’t on your tailnet', 'Mac mini can’t be reached until it is. Devices…']);
    show(s, mini(FORGOT));
    await settle();
    expect([line(), means()]).toEqual(['Mac mini doesn’t have this Mac linked any more', 'Unlink it here, then link again. Devices…']);
    // Connected, its square stays solid.
    expect(el.querySelector('.ca-devbadge.is-away')).toBeNull();
    act(() => el.querySelector<HTMLButtonElement>('.ca-thread-away .ca-linkbtn')!.click());
    await settle();
    expect(engine.sent('show_main').at(-1)).toEqual({ reveal: { kind: 'settings', section: 'devices' } });
  });

  it('is still a failure, said as one, while the Mac is there to read it', async () => {
    engine.answer('session_page', () => {
      throw 'its record doesn’t parse';
    });
    show(remote(), mini(HERE));
    await settle();
    expect(el.textContent).toContain('its record doesn’t parse');
    expect(line()).toBeNull();
  });
});

describe('the box of a session on a Mac that’s away', () => {
  beforeEach(() => engine.answer('session_page', unread));

  it('is the one you were writing in, and sends once the Mac is back', async () => {
    const s = remote();
    show(s, mini(HERE));
    await settle();
    const same = box();
    write('Then try it under load');
    act(() => same.focus());
    show(s, mini(GONE));
    await settle();
    expect(box()).toBe(same);
    expect(document.activeElement).toBe(same);
    expect(box().value).toBe('Then try it under load');
    expect(note()).toBe('Kept as a draft until it’s back');
    expect([send().disabled, send().title]).toEqual([true, 'Send works once Mac mini is back']);
    // Nor does ⏎ send it.
    act(() => void same.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', bubbles: true, cancelable: true })));
    await settle();
    expect(engine.sent('send_to_session')).toEqual([]);
    expect(box().value).toBe('Then try it under load');
    write('Then try it under load, twice');
    expect(readDraft(s.key)).toBe('Then try it under load, twice');
    show(s, mini(HERE));
    await settle();
    expect(box()).toBe(same);
    expect(box().value).toBe('Then try it under load, twice');
    expect(send().disabled).toBe(false);
    writeDraft(s.key, '');
  });

  it('sends a skill written meanwhile as its harness names it, once the Mac has said which it has', async () => {
    let there = false;
    engine.answer('session_skills', () => {
      if (!there) return unread();
      return { folders: [], accounts: [{ account: 'codex', skills: [{ name: 'ship', description: 'Ships it', typed: true, byModel: true, written: { claude: '/ship', codex: '$ship' }, uses: 0, lastUsed: 0 }] }] };
    });
    engine.answer('send_to_session', () => ({ via: 'typed', note: '' }));
    const s = remote({ key: '@mini:codex:codex:away-skill', harness: 'codex', account: 'codex' });
    show(s, mini(GONE));
    await settle();
    write('/ship the retry');
    await settle();
    there = true;
    show(s, mini(HERE));
    await settle();
    act(() => send().click());
    await settle();
    expect(engine.sent('send_to_session').map((a) => a.text)).toEqual(['$ship the retry']);
  });

  it('says you can write ahead, an answer to one that asks, and until when', async () => {
    const s = remote();
    show(s, mini(GONE));
    await settle();
    const hint = () => el.querySelector('.ca-composer-field')!.textContent + (box().placeholder ?? '');
    expect(hint()).toContain('Write now, send once it’s back');
    expect(note()).toBeNull();
    show(s, mini(OFF));
    expect(hint()).toContain('Write now, send once it’s connected');
    show({ ...s, status: 'needs' }, mini(GONE));
    expect(hint()).toContain('Write your answer now, send it once it’s back');
    // What it asks can't be answered there now, so nothing offers to.
    expect(el.querySelector('.ca-approval')).toBeNull();
  });

  it('offers nothing over the box that its Mac would have to do', async () => {
    const moveAccounts = { run: vi.fn(), targets: [{ account: 'claude2' }] };
    const actions = { resume: { label: 'Resume', run: vi.fn() }, moveAccounts } as unknown as SessionPanelProps['actions'];
    const s = remote({ status: 'error', live: false, cutOff: fx.NOW - 9 * MIN });
    show(s, mini(HERE), { actions });
    await settle();
    expect(el.querySelectorAll('.ca-blocker button').length).toBeGreaterThan(0);
    show(s, mini(GONE), { actions });
    await settle();
    expect(el.querySelector('.ca-blocker-title')?.textContent).toContain('Cut off');
    expect(el.querySelectorAll('.ca-blocker button')).toHaveLength(0);
  });

  it('names its account without the picker', async () => {
    show(remote(), mini(GONE));
    await settle();
    const foot = el.querySelector('.ca-composer-footrow')!;
    expect(foot.textContent).toContain('claude');
    expect(foot.querySelectorAll('[aria-haspopup]')).toHaveLength(0);
    expect(foot.querySelector('.ca-devbadge.is-away')?.textContent).toContain('Mac mini');
  });

  it('gives way still on a Mac that’s there and takes no messages from here', async () => {
    show(remote(), mini({ ...HERE, remoteControl: false }));
    await settle();
    expect(box()).toBeNull();
    expect(el.querySelector('.ca-sessinsp-remote')).not.toBeNull();
  });
});

describe('the header and the strip of a session on a Mac that’s away', () => {
  beforeEach(() => engine.answer('session_page', unread));

  it('says the Mac is away, and that it was working when it was last seen, without counting on', async () => {
    const s = remote({ status: 'working', statusSince: fx.NOW - 9 * MIN });
    show(s, mini(HERE));
    expect(el.querySelector('.ca-devbadge-away')).toBeNull();
    show(s, mini(GONE));
    await settle();
    const chip = el.querySelector('header .ca-devbadge')!;
    expect(chip.classList).toContain('is-away');
    expect(chip.textContent).toBe('Mac miniaway');
    expect(el.textContent).toContain('Working when last seen');
    expect(el.querySelector('.ca-glyph')?.classList).toContain('is-still');
    // At the corner of a bot's face too.
    show(remote({ status: 'working', bot: { id: 'b-sec', slug: 'security', name: 'Security', n: 2, current: true } }), mini(GONE));
    expect(el.querySelector('.ca-botmark-badge > .ca-glyph')?.classList).toContain('is-still');
    await settle();
  });

  it('keeps the head’s buttons in place, off, saying why, with Next going on', async () => {
    const onNext = vi.fn();
    const does = (label: string) => ({ label, run: vi.fn() });
    const s = remote({ status: 'unread' });
    const actions = { seen: does('Mark as seen'), done: does('Done'), snooze: { label: 'Snooze', items: [does('In an hour')] }, close: does('Close session'), archive: does('Archive') };
    const strip = {
      hotkeys: {},
      actions,
      queue: { waiting: true, next: { ...fx.barItem({ key: 'claude:claude:other' }), title: 'Another' }, onNext },
    } as unknown as Partial<SessionPanelProps>;
    show(s, mini(HERE), strip);
    await settle();
    const buttons = () => [...el.querySelectorAll<HTMLButtonElement>('.ca-panelhead-acts .ca-hotkey:not(.is-split-more)')];
    const were = buttons().map((b) => b.querySelector('.ca-hotkey-label, span')?.textContent);
    expect(buttons().map((b) => b.disabled)).toEqual([false, false, false, false]);
    show(s, mini(GONE), strip);
    await settle();
    expect(buttons().map((b) => b.querySelector('.ca-hotkey-label, span')?.textContent)).toEqual(were);
    for (const b of buttons()) expect([b.disabled, b.title]).toEqual([true, expect.stringContaining('Mac mini is away, and it keeps its own sessions: this works once it’s back')]);
    const next = [...el.querySelectorAll<HTMLButtonElement>('.ca-hotkeys button')].find((b) => b.textContent?.startsWith('Next'))!;
    act(() => next.click());
    expect(onNext).toHaveBeenCalledOnce();
  });
});

const BOT: BotItem = fx.bot({ id: '@mini:b-kes', slug: 'kestrel', name: 'Kestrel', said: 1 });

describe('a bot on a Mac that’s away', () => {
  const bot = (device: DeviceView, session: Session, b = BOT) => {
    const lane = fx.lane({ id: '@mini:/r/app', path: '/r/app' });
    root ??= createRoot(el);
    act(() => root!.render(<BotPanel bot={b} session={session} lane={lane} device={device} now={fx.NOW} usage={[]} lanes={[lane]} onEdit={() => {}} report={{ error: () => {}, info: () => {} }} />));
  };
  const talk = (over: Partial<BotConversation> = {}) => ({ entries: [{ kind: 'reply', at: fx.NOW - 20 * MIN, text: 'The notes are up to date.' }], start: 4, total: 5, ...over }) as BotConversation;
  const stand = (over: Partial<Session> = {}) => remote({ title: 'Kestrel', excerpt: 'Nothing new in the notes.', bot: { id: BOT.id, slug: BOT.slug, name: BOT.name, n: 0, current: false }, ...over });

  it('ends on the line, under its session’s last words, where it was never read here', async () => {
    engine.answer('bot_conversation', unread);
    bot(mini(GONE), stand());
    await settle();
    expect(thread()?.classList).toContain('is-away');
    expect([line(), means()]).toEqual(['Mac mini went away 2m ago', 'The conversation shows as soon as it’s back.']);
    // One that has a session, whose words the board has.
    show(remote({ excerpt: 'Nothing new in the notes.', bot: { id: BOT.id, slug: BOT.slug, name: BOT.name, n: 1, current: true } }), mini(GONE), { bot: BOT });
    await settle();
    expect(el.querySelector('.ca-botconv')?.textContent).toContain('Nothing new in the notes.');
    expect([line(), means()]).toEqual(['Mac mini went away 2m ago', 'The rest of the conversation shows as soon as it’s back.']);
    expect(el.querySelector('[role=alert]')).toBeNull();
    expect(el.textContent).not.toContain('couldn’t read');
  });

  it('shows the page kept here, with where the rest is instead of a way to it, and reads again once it’s back', async () => {
    engine.answer('bot_conversation', () => talk());
    const s = stand();
    bot(mini(GONE), s);
    await settle();
    expect(thread()?.textContent).toContain('The notes are up to date.');
    expect(el.querySelector('.ca-botconv-earlier')).toBeNull();
    expect(el.querySelector('.ca-thread-start')?.textContent).toBe('Earlier messages are on Mac mini');
    expect(means()).toBeNull();
    const before = engine.sent('bot_conversation').length;
    bot(mini(HERE), s);
    await settle();
    expect(engine.sent('bot_conversation').length).toBe(before + 1);
    expect(line()).toBeNull();
    expect(el.querySelector('.ca-botconv-earlier')).not.toBeNull();
  });

  it('keeps what was read, with one line under it, where this Mac may keep no page of it', async () => {
    engine.answer('bot_conversation', () => talk());
    const s = stand();
    bot(mini(HERE), s);
    await settle();
    engine.answer('bot_conversation', unread);
    bot(mini(GONE), s);
    await settle();
    expect(thread()?.textContent).toContain('The notes are up to date.');
    expect([...el.querySelectorAll('.ca-thread-away')].map((l) => l.textContent)).toEqual(['Mac mini went away 2m ago']);
    expect(el.querySelector('[role=alert]')).toBeNull();
  });

  it('says of one that has said nothing yet that its Mac is away, and no more', async () => {
    bot(mini(GONE), stand(), { ...BOT, said: undefined });
    await settle();
    expect(thread()?.textContent).toContain('No session yet');
    expect([line(), means()]).toEqual(['Mac mini went away 2m ago', null]);
  });

  it('is still a failure, said as one, while the Mac is there', async () => {
    engine.answer('bot_conversation', () => {
      throw 'its log doesn’t parse';
    });
    bot(mini(HERE), stand());
    await settle();
    expect(el.querySelector('.ca-botconv-failed')?.textContent).toContain('its log doesn’t parse');
  });

  it('keeps its box to write in, which doesn’t send', async () => {
    engine.answer('bot_conversation', unread);
    bot(mini(HERE), stand());
    await settle();
    const field = el.querySelector<HTMLTextAreaElement>('.ca-botbox-text')!;
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(field, 'Add the new flag');
      field.dispatchEvent(new Event('input', { bubbles: true }));
    });
    bot(mini(GONE), stand());
    await settle();
    expect(el.querySelector('.ca-botbox-text')).toBe(field);
    expect(field.value).toBe('Add the new flag');
    expect(note()).toBe('Kept as a draft until it’s back');
    expect(send().disabled).toBe(true);
    act(() => void field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', bubbles: true, cancelable: true })));
    await settle();
    expect(engine.sent('bot_op').filter((a) => (a.op as { op: string }).op === 'send')).toEqual([]);
    expect(field.value).toBe('Add the new flag');
  });
});
