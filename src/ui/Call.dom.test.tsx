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
    expect(text()).toContain('What you say on a call goes to OpenAI');
    expect(place).not.toHaveBeenCalled();
    await press('Call');
    expect(place.mock.calls[0][0]).toBe('bot:b1');
    expect(text()).toContain('Listening');
    // The next is made at once.
    await press('Hang up');
    expect(line.hangUp).toHaveBeenCalledOnce();
    await act(async () => engine.emitTo('main', 'call-open', 'bot:b1'));
    expect(place).toHaveBeenCalledTimes(2);
    // Who it's to is taken each time, so a page that reloads doesn't call them again.
    expect(engine.sent('call_asked')).toHaveLength(2);
  });

  it('says it again to one told before what was said earlier went too', async () => {
    localStorage.setItem('codealong.callTold.OpenAI', '1');
    await up();
    expect(text()).toContain('as do the last of what was said here and the replies');
    expect(place).not.toHaveBeenCalled();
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
    expect(text()).toContain('Call ended: nobody had said anything for 3 minutes.');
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
    await press('Hang up');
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
