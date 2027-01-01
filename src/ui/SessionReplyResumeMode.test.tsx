// @vitest-environment jsdom
// The mode a session that isn't running goes on in, picked at the left of its box's foot and sent
// with the message that resumes it, on this machine or another (start.ts `resumeMode`).
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import * as fx from '../testing/fixtures';
import type { Session, StartAccount } from '../types';
import { Reply } from './SessionReply';

globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

const offered = [
  { kind: 'asks' as const, label: 'Manual', detail: '', id: 'default' },
  { kind: 'plan' as const, label: 'Plan', detail: '', id: 'plan' },
  { kind: 'auto' as const, label: 'Auto', detail: '', id: 'auto' },
];

const account: StartAccount = {
  ...fx.startAccount({ name: 'claude', models: [{ id: 'opus', label: 'Opus' }], efforts: [] }),
  places: [
    { place: 'terminal', label: 'Ghostty', modes: { offered, kept: ['plan'], otherwise: 'auto' } },
    { place: 'claude-app', label: 'Claude app' },
  ],
  resumes: ['terminal', 'claude-app'],
};

const resumed: Array<{ key: string; resume: unknown }> = [];

async function shown(key: string) {
  const s: Session = fx.session({ key, title: 'Disk health', harness: 'claude', account: 'claude', status: 'idle', live: false, surface: 'cli', mode: { kind: 'skips', label: 'Bypass', detail: '' } });
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  act(() => root.render(createElement(Reply, { session: s, terminal: 'Ghostty', onOpen: vi.fn() })));
  for (let i = 0; i < 4; i++) await settle();
  const chip = () => host.querySelector<HTMLButtonElement>('.ca-modemenu:not(.ca-boxplace) .ca-modemenu-chip');
  const box = host.querySelector('textarea')!;
  return {
    host,
    chip,
    box,
    send: async (text: string) => {
      act(() => {
        Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(box, text);
        box.dispatchEvent(new Event('input', { bubbles: true }));
      });
      act(() => void box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })));
      await settle();
    },
    unmount: () => {
      act(() => root.unmount());
      host.remove();
    },
  };
}

describe('the mode a session that isn’t running goes on in', () => {
  beforeEach(() => {
    localStorage.clear();
    resumed.length = 0;
    engine.answer('start_options', () => ({ accounts: [account], codexProjects: [], claudeModels: [] }));
    engine.answer('device_start_options', () => ({ accounts: [account], codexProjects: [], claudeModels: [] }));
    engine.answer('session_way', () => ({ kind: 'resume', app: 'Ghostty' }));
    engine.answer('session_pending', () => null);
    engine.answer('resume_session', (args: unknown) => {
      resumed.push(args as { key: string; resume: unknown });
      return { message: 'Resumed “Disk health” in Ghostty.', opened: false };
    });
  });

  // One on another machine had no mode, model or place to pick (2027-01-01).
  it.each(['claude:claude:here', '@mini:claude:claude:there'])('is picked in the box of %s and goes with the message', async (key) => {
    const { host, chip, box, send, unmount } = await shown(key);
    expect(chip()?.textContent?.trim()).toBe('Auto');
    act(() => chip()!.click());
    await settle();
    const opts = Array.from(host.querySelectorAll<HTMLButtonElement>('.ca-modemenu:not(.ca-boxplace) .ca-picker-opt'));
    expect(opts.map((o) => o.querySelector('.ca-picker-title')?.textContent?.trim())).toEqual(['Manual', 'Plan', 'Auto']);
    act(() => opts[0].click());
    await settle();
    expect(chip()?.textContent?.trim()).toBe('Manual');
    // ⇧⇥ steps on from it, as in a running one's box.
    act(() => void box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', shiftKey: true, bubbles: true, cancelable: true })));
    expect(chip()?.textContent?.trim()).toBe('Plan');
    expect(resumed).toEqual([]);
    await send('Go on');
    expect(resumed.map((r) => [r.key, r.resume])).toEqual([[key, { place: 'terminal', model: null, effort: null, mode: 'plan' }]]);
    unmount();
  });

  it('asks for none when none was picked, so it goes on as its harness has it', async () => {
    const { send, unmount } = await shown('claude:claude:plain');
    await send('Go on');
    expect(resumed.map((r) => r.resume)).toEqual([{ place: 'terminal', model: null, effort: null }]);
    unmount();
  });
});
