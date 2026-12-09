// @vitest-environment jsdom
import '../testing/dom';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { attachBotSession } from '../api';
import { lane, session } from '../testing/fixtures';
import type { BotItem } from '../types';
import { BotAttachDialog } from './BotAttach';

vi.mock('../api', async (original) => ({
  ...(await original<typeof import('../api')>()),
  attachBotSession: vi.fn(),
}));

let cleanup: (() => void) | null = null;

afterEach(() => {
  cleanup?.();
  cleanup = null;
  vi.mocked(attachBotSession).mockReset();
});

function bot(over: Partial<BotItem> = {}): BotItem {
  return {
    id: 'b-sec',
    slug: 'security',
    name: 'Security Watch',
    prompt: 'Keep watch.',
    folder: '/r/app',
    account: 'claude',
    freshAfter: '',
    quiet: true,
    paused: false,
    may: { send: true, start: true, wake: false },
    createdAt: 0,
    updatedAt: 0,
    n: 1,
    waiting: 0,
    triggers: [],
    past: [],
    runs: [],
    notes: '/n.md',
    ...over,
  };
}

function mount(b: BotItem) {
  const done: string[] = [];
  let closed = 0;
  const host = document.createElement('div');
  document.body.append(host);
  const root = createRoot(host);
  const l = lane({ id: '/r/app', callsign: 'app-fix' });
  const s = session({ key: 'claude:claude:s1', title: 'Fix flaky build', account: 'claude' });
  act(() =>
    root.render(
      <BotAttachDialog
        bot={b}
        session={s}
        lane={l}
        onClose={() => void closed++}
        onDone={(said) => done.push(said)}
      />,
    ),
  );
  cleanup = () => {
    act(() => root.unmount());
    host.remove();
  };
  return { host, done, closed: () => closed };
}

describe('BotAttachDialog', () => {
  it('submits an optional note and wakes the bot by default', async () => {
    vi.mocked(attachBotSession).mockResolvedValue(123);
    const { host, done } = mount(bot());
    const input = host.querySelector<HTMLInputElement>('input:not([type="checkbox"])')!;
    act(() => {
      const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!;
      set.call(input, '  Watch CI and fix failures  ');
      input.dispatchEvent(new Event('input', { bubbles: true }));
    });
    const form = host.querySelector('form')!;
    await act(async () => {
      form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    });
    expect(attachBotSession).toHaveBeenCalledWith('b-sec', 'claude:claude:s1', 'Watch CI and fix failures', true);
    expect(done).toEqual(['Put “Fix flaky build” under Security Watch.']);
  });

  it('attaches quietly when Tell now is unticked and surfaces caveat when bot cannot send', async () => {
    vi.mocked(attachBotSession).mockResolvedValue(456);
    const { host, done } = mount(bot({ may: { send: false, start: true, wake: false } }));
    expect(host.textContent).toContain('may not message sessions directly');
    const check = host.querySelector<HTMLInputElement>('input[type="checkbox"]')!;
    const input = host.querySelector<HTMLInputElement>('input:not([type="checkbox"])')!;
    act(() => check.click());
    expect(check.checked).toBe(false);
    expect(input.disabled).toBe(true);
    await act(async () => {
      host.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    });
    expect(attachBotSession).toHaveBeenCalledWith('b-sec', 'claude:claude:s1', null, false);
    expect(done).toEqual(['Put “Fix flaky build” under Security Watch quietly.']);
  });

  it('shows server rejection errors without closing', async () => {
    vi.mocked(attachBotSession).mockRejectedValue(new Error('Boundary group keeps it out.'));
    const { host, done, closed } = mount(bot());
    await act(async () => {
      host.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    });
    expect(host.querySelector('.ca-form-error')?.textContent).toBe('Boundary group keeps it out.');
    expect(done).toEqual([]);
    expect(closed()).toBe(0);
  });
});
