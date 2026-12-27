// @vitest-environment jsdom
// The call window's card (Call.tsx): that you're told where your voice goes before the first call
// and never dialed before you say so, what it shows as the engine says how the call goes, and that
// it closes by itself only when you ended it. The microphone and WebRTC are call.test.ts's.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createRoot, type Root } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import type { CallNow } from '../types';

const line = { id: 'c1', mute: vi.fn(), hangUp: vi.fn() };
const place = vi.fn();
vi.mock('../call', async (real) => ({ ...(await real<typeof import('../call')>()), placeCall: (...a: unknown[]) => place(...a) }));

import { Call } from './Call';

const plan = { with: 'bot:b1', name: 'Triage', bot: true, face: null, account: 'codex', audioGoesTo: 'OpenAI' };
const call = (over: Partial<CallNow> = {}): CallNow => ({ ...plan, id: 'c1', startedAt: Date.now(), phase: 'listening', waitsFor: null, lines: [], ended: false, whyEnded: null, ...over });
const text = () => document.querySelector('.ca-call')?.textContent ?? '';
const press = (label: string) =>
  act(async () => {
    const b = [...document.querySelectorAll<HTMLButtonElement>('.ca-call button')].find((x) => x.getAttribute('aria-label') === label || x.textContent === label);
    if (!b) throw new Error(`no ${label} in: ${text()}`);
    b.click();
  });
const calls = (cmd: 'close_call') => engine.sent(cmd).length;

let root: Root | null = null;
afterEach(() => {
  act(() => root?.unmount());
  root = null;
  document.body.replaceChildren();
});

beforeEach(() => {
  localStorage.clear();
  for (const f of [line.mute, line.hangUp, place]) f.mockReset();
  place.mockResolvedValue({ on: line, call: call() });
  engine.answer('call_asked', () => 'bot:b1');
  engine.answer('call_plan', () => plan);
});

async function up() {
  root = createRoot(document.body.appendChild(document.createElement('div')));
  act(() => root!.render(<Call />));
  await settle();
  await settle();
}

describe('the call window', () => {
  it('says where your voice goes the first time, and calls once you say so', async () => {
    await up();
    expect(text()).toContain('What you say goes to OpenAI');
    expect(place).not.toHaveBeenCalled();
    await press('Talk');
    expect(place.mock.calls[0][0]).toBe('bot:b1');
    expect(text()).toContain('Listening');
    // The next is made at once.
    await press('End');
    expect(line.hangUp).toHaveBeenCalledOnce();
    await act(async () => engine.emitTo('main', 'call-open', 'bot:b1'));
    expect(place).toHaveBeenCalledTimes(2);
    // Who it's to is taken each time, so a page that reloads doesn't call them again.
    expect(engine.sent('call_asked')).toHaveLength(2);
  });

  it('says it again to one told before what was said earlier went too', async () => {
    localStorage.setItem('codealong.callTold.OpenAI', '1');
    await up();
    expect(text()).toContain('as do recent messages here and the replies');
    expect(place).not.toHaveBeenCalled();
  });

  it('tells you apart what goes there of your queue, which is more', async () => {
    localStorage.setItem('codealong.callToldAll.OpenAI', '1');
    engine.answer('call_plan', () => ({ ...plan, with: 'queue', name: 'Your queue', bot: false }));
    await up();
    expect(text()).toContain('as does what waits on you as you go through it');
    expect(text()).toContain('decision model');
    expect(place).not.toHaveBeenCalled();
    await press('Talk');
    expect(place.mock.calls[0][0]).toBe('queue');
  });

  it('shows what a talk with your queue is about to do, to stop or have done now', async () => {
    localStorage.setItem('codealong.callToldAll.OpenAI', '1');
    engine.answer('call_queue', () => null);
    await up();
    const act1 = { id: 'a1', label: 'Merge #409, Retry webhooks once', key: 'k', forMs: 8000, leftMs: 8000, held: false, at: Date.now() };
    await act(async () => engine.emit('call', call({ queue: { at: 'k', title: 'Retry webhooks once', left: 1, dealt: 0, acts: [act1], asked: [], opened: 0, open: null } })));
    expect(text()).toContain('1 left');
    expect(text()).toContain('Merge #409, Retry webhooks once');
    await press('Cancel: Merge #409, Retry webhooks once');
    await press('Now');
    const none = { cancel: null, now: null, show: null };
    expect(engine.sent('call_queue')).toEqual([{ ask: { ...none, call: 'c1', cancel: 'a1' } }, { ask: { ...none, call: 'c1', now: 'a1' } }]);
    // Ended with that on its way, it stays up for the engine to say whether it was done.
    await press('End');
    expect(line.hangUp).toHaveBeenCalledOnce();
    expect(calls('close_call')).toBe(0);
    await act(async () => engine.emit('call', call({ ended: true, whyEnded: '“Merge #409, Retry webhooks once” wasn’t done' })));
    expect(text()).toContain('Ended: “Merge #409, Retry webhooks once” wasn’t done.');
  });

  it('fills Cancel from where its time was as it came, however often it’s told of again', async () => {
    localStorage.setItem('codealong.callToldAll.OpenAI', '1');
    vi.useFakeTimers({ toFake: ['Date'], now: 1_000_000 });
    try {
      await up();
      const its = { id: 'a1', label: 'Merge #409', key: 'k', forMs: 8000, leftMs: 8000, held: false, at: 1_000_000 };
      const tell = (over: object, words: string) => act(async () => engine.emit('call', call({ lines: [{ mine: false, text: words, saying: true }], queue: { at: 'k', title: 'x', left: 1, dealt: 0, acts: [{ ...its, ...over }], asked: [], opened: 0, open: null } })));
      const gone = () => document.querySelector<HTMLElement>('.ca-callact-cancel')!.style.getPropertyValue('--act-gone');
      vi.setSystemTime(1_002_000);
      await tell({}, 'Merging');
      expect(gone()).toBe('-2000ms');
      // Another word a while later: its bar has run on by itself.
      vi.setSystemTime(1_005_000);
      await tell({}, 'Merging it');
      expect(gone()).toBe('-2000ms');
      // Held as you speak, it's drawn anew.
      await tell({ held: true, leftMs: 3000 }, 'Merging it');
      expect(gone()).toBe('-5000ms');
    } finally {
      vi.useRealTimers();
    }
  });

  it('puts itself away with nothing heard when you say not now', async () => {
    await up();
    await press('Not now');
    expect([place.mock.calls.length, calls('close_call'), text()]).toEqual([0, 1, '']);
  });

  it('shows what’s said and where they are with it', async () => {
    localStorage.setItem('codealong.callToldAll.OpenAI', '1');
    await up();
    await act(async () => engine.emit('call', call({ phase: 'working', lines: [{ mine: true, text: 'Run the tests', saying: false }, { mine: false, text: 'I’ll pass', saying: true }] })));
    expect(text()).toContain('Working on it');
    expect([...document.querySelectorAll('.ca-live-line')].map((l) => l.className)).toEqual(['ca-live-line is-you', 'ca-live-line is-live']);
    await press('Mute');
    expect(line.mute).toHaveBeenCalledWith(true);
    expect(text()).toContain('You’re muted');
  });

  it('stays up to say why a call ended by itself, and another’s end isn’t its own', async () => {
    localStorage.setItem('codealong.callToldAll.OpenAI', '1');
    await up();
    await act(async () => engine.emit('call', call({ id: 'c0', ended: true, whyEnded: 'an earlier one' })));
    expect(text()).toContain('Listening');
    await act(async () => engine.emit('call', call({ ended: true, whyEnded: 'nobody had said anything for 3 minutes' })));
    expect(text()).toContain('Ended: nobody had said anything for 3 minutes.');
    expect([line.hangUp.mock.calls.length, calls('close_call')]).toEqual([1, 0]);
    await press('Close');
    expect(calls('close_call')).toBe(1);
  });

  it('hangs up, and mutes, what you hung up or muted before its line was here', async () => {
    localStorage.setItem('codealong.callToldAll.OpenAI', '1');
    const answers: ((v: unknown) => void)[] = [];
    place.mockImplementation(() => new Promise((resolve) => answers.push(resolve)));
    await up();
    // The engine has it on while the page still sets the connection up.
    await act(async () => engine.emit('call', call({ phase: 'listening' })));
    await press('End');
    expect(line.hangUp).not.toHaveBeenCalled();
    await act(async () => answers[0]({ on: line, call: call() }));
    expect([line.hangUp.mock.calls.length, text()]).toEqual([1, '']);

    await act(async () => engine.emitTo('main', 'call-open', 'bot:b1'));
    await act(async () => engine.emit('call', call({ phase: 'listening' })));
    await press('Mute');
    expect(line.mute).not.toHaveBeenCalled();
    await act(async () => answers[1]({ on: line, call: call() }));
    expect(line.mute.mock.calls).toEqual([[true]]);
    expect(text()).toContain('You’re muted');
  });

  it('says why there can’t be a call', async () => {
    engine.answer('call_plan', () => {
      throw 'No account with a voice has room left in its limits just now.';
    });
    await up();
    expect(text()).toContain('No account with a voice has room left');
    expect(place).not.toHaveBeenCalled();
  });
});
