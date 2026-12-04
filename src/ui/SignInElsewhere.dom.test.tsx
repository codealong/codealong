// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import type { SignInRun } from '../types';
import { signInBlocked } from './AccountDevices';
import { SignInElsewhere } from './SignInElsewhere';

const run = (over: Partial<SignInRun> = {}): SignInRun => ({ id: 's1', account: 'claude2', state: 'waiting', url: 'https://claude.ai/oauth/authorize?x=1', paste: true, ...over });

let unmount: (() => void) | null = null;
afterEach(() => {
  unmount?.();
  unmount = null;
});

/** The dialog for signing claude2 in on the Mac mini, as Settings opens it. */
function open(): HTMLElement {
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  act(() => root.render(<SignInElsewhere device={{ short: 'aa11', name: 'Mac mini' }} account="claude2" harness="claude" onClose={() => {}} />));
  unmount = () => {
    act(() => root.unmount());
    host.remove();
  };
  return host;
}

/** Types into a field as a person does, so React hears it. */
function type(input: HTMLInputElement, text: string) {
  const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set;
  act(() => {
    set?.call(input, text);
    input.dispatchEvent(new Event('input', { bubbles: true }));
  });
}

const buttons = (host: HTMLElement) => Array.from(host.querySelectorAll('button')).map((b) => b.textContent?.trim());

describe('signing an account in on another Mac', () => {
  it('shows the page, hands the code its page gives back to that Mac, and says once it’s signed in', async () => {
    engine.answer('device_sign_in', run());
    engine.answer('device_sign_in_code', () => run({ state: 'done' }));
    const host = open();
    await settle();
    expect(engine.sent('device_sign_in')).toEqual([{ device: 'aa11', account: 'claude2' }]);
    expect(buttons(host)).toContain('Open the sign-in page');
    expect(host.querySelector('.ca-signin-url')?.textContent).toBe('https://claude.ai/oauth/authorize?x=1');
    type(host.querySelector<HTMLInputElement>('.ca-signin input')!, 'abc#def');
    act(() => void host.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })));
    await settle();
    expect(engine.sent('device_sign_in_code')).toEqual([{ device: 'aa11', id: 's1', code: 'abc#def' }]);
    expect(host.textContent).toContain('claude2 is signed in on Mac mini.');
    unmount?.();
    unmount = null;
    expect(engine.sent('device_sign_in_cancel'), 'one that’s done is left alone').toEqual([]);
  });

  it('shows a code to enter on the page, with no box, and stops a sign-in closed before it’s done', async () => {
    engine.answer('device_sign_in', run({ url: 'https://auth.openai.com/codex/device', code: 'JB0K-TOE3M', paste: false }));
    const host = open();
    await settle();
    expect(host.querySelector('.ca-signin-code')?.textContent).toBe('JB0K-TOE3M');
    expect(host.querySelector('.ca-signin input')).toBeNull();
    unmount?.();
    unmount = null;
    expect(engine.sent('device_sign_in_cancel')).toEqual([{ device: 'aa11', id: 's1' }]);
  });

  it('says why one failed, and Try again starts afresh', async () => {
    let asked = 0;
    engine.answer('device_sign_in', () => {
      asked += 1;
      if (asked === 1) throw new Error('Mac mini doesn’t know that request.');
      return run();
    });
    const host = open();
    await settle();
    expect(host.querySelector('.ca-form-error')?.textContent).toBe('Mac mini doesn’t know that request.');
    act(() => Array.from(host.querySelectorAll('button')).find((b) => b.textContent === 'Try again')!.click());
    await settle();
    expect(asked).toBe(2);
    expect(buttons(host)).toContain('Open the sign-in page');
  });

  it('is offered only where that Mac is there and lets its linked devices act on it', () => {
    expect(signInBlocked({ name: 'Mac mini', online: true, remoteControl: true })).toBeNull();
    expect(signInBlocked({ name: 'Mac mini', online: false, remoteControl: true })).toBe('Mac mini is away.');
    expect(signInBlocked({ name: 'Mac mini', online: true, remoteControl: false })).toMatch(/Let my linked devices act on sessions here/);
  });
});
