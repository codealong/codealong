// @vitest-environment jsdom
import '../testing/dom';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import * as fx from '../testing/fixtures';
import type { CliVersion, Training, Usage } from '../types';
import { StatusBar } from './StatusBar';

const NOW = 1_750_000_000_000;
let cleanup: (() => void) | null = null;
const realResizeObserver = globalThis.ResizeObserver;

afterEach(() => {
  cleanup?.();
  cleanup = null;
  globalThis.ResizeObserver = realResizeObserver;
  vi.useRealTimers();
});

function mountBar(usage: Usage[], training?: Training[], versions: { list?: CliVersion[]; onUpdate?: (account: string, harness: string) => void } = {}) {
  if (typeof globalThis.ResizeObserver === 'undefined') {
    globalThis.ResizeObserver = class {
      observe() {}
      unobserve() {}
      disconnect() {}
    } as unknown as typeof ResizeObserver;
  }
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  cleanup = () => {
    act(() => root.unmount());
    host.remove();
  };
  act(() => {
    root.render(
      <StatusBar
        usage={usage}
        now={NOW}
        training={training}
        cliVersions={versions.list}
        onUpdateCli={versions.onUpdate}
        onUsage={() => {}}
        onSignIn={() => {}}
      />,
    );
  });
  return host;
}

describe('StatusBar account email', () => {
  it('shows the associated email in the hover popover when present, and omits it when absent', () => {
    vi.useFakeTimers();
    const claude = fx.usage({
      account: 'claude',
      plan: 'Max 20x',
      asOf: NOW - 60_000,
      meters: [fx.meter({ key: '5h', label: '5h', percent: 42 }), fx.meter({ key: 'week', label: 'Week', percent: 63 })],
      signedInAs: { email: 'sam@home.example' },
    });
    const cursor = fx.usage({
      account: 'cursor',
      harness: 'cursor',
      plan: 'Pro',
      asOf: NOW - 60_000,
      meters: [fx.meter({ key: 'month', label: 'Month', percent: 38 })],
    });
    const training: Training[] = [
      { account: 'claude', state: 'on', note: 'Help improve Claude is on.', asOf: NOW - 60_000, canStop: true, url: 'https://claude.ai/settings/data-privacy-controls' },
      { account: 'cursor', state: 'on', note: 'Privacy mode is off.', asOf: NOW - 60_000, canStop: false, url: null },
    ];

    const host = mountBar([claude, cursor], training);
    const chipOf = (name: string) =>
      Array.from(host.querySelectorAll<HTMLButtonElement>('.ca-statusbar-accts .ca-uchip')).find(
        (c) => c.querySelector('.ca-uchip-name')?.textContent === name,
      )!;

    act(() => {
      chipOf('claude').dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body }));
      vi.advanceTimersByTime(200);
    });
    const card = document.querySelector('.ca-usage-popover')!;
    expect(card).toBeTruthy();
    expect(card.querySelector('.ca-ucard-email')?.textContent).toBe('sam@home.example');
    expect(chipOf('claude').getAttribute('aria-label')).toContain('claude, Max 20x, sam@home.example.');

    act(() => {
      chipOf('claude').dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: document.body }));
      chipOf('cursor').dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body }));
      vi.advanceTimersByTime(200);
    });
    const nextCard = document.querySelector('.ca-usage-popover')!;
    expect(nextCard.querySelector('.ca-uchip-name')?.textContent).toBe('cursor');
    expect(nextCard.querySelector('.ca-ucard-email')).toBeNull();
  });

  it('includes the email in the chip tooltip when no hover popover opens', () => {
    const codex = fx.usage({
      account: 'codex',
      harness: 'codex',
      plan: 'Pro',
      asOf: NOW - 60_000,
      meters: [fx.meter({ key: '5h', label: '5h', percent: 20 })],
      signedInAs: { email: 'sam@work.example' },
    });
    const host = mountBar([codex]);
    const chip = host.querySelector<HTMLButtonElement>('.ca-statusbar-accts .ca-uchip')!;
    expect(chip.title).toContain('sam@work.example');
    expect(chip.getAttribute('aria-label')).toContain('codex, Pro, sam@work.example.');
  });
});

describe('StatusBar command lines', () => {
  const version = (account: string, over: Partial<CliVersion> = {}): CliVersion => ({ account, installed: '0.177.3', latest: '0.180.0', outdated: true, update: 'codex update', note: null, ...over });
  const codex = (account: string) => fx.usage({ account, harness: 'codex', plan: 'Pro', asOf: NOW - 60_000, meters: [fx.meter({ key: '5h', label: '5h', percent: 20 })] });
  const chips = (host: HTMLElement) => Array.from(host.querySelectorAll<HTMLButtonElement>('.ca-statusbar-accts .ca-uchip'));

  it('marks an account whose command line is behind, and its card updates it', () => {
    vi.useFakeTimers();
    const onUpdate = vi.fn();
    const host = mountBar([codex('codex'), codex('codex-work'), fx.usage({ account: 'claude' })], undefined, { list: [version('codex'), version('codex-work'), version('claude', { installed: '2.1.358', latest: '2.1.358', outdated: false, update: 'claude update' })], onUpdate });
    const [own, , claude] = chips(host);
    expect(chips(host).map((c) => !!c.querySelector('.ca-uchip-update'))).toEqual([true, true, false]);
    expect(own.title).toBe('');
    expect(own.getAttribute('aria-label')).toContain('Codex 0.177.3, 0.180.0 is out');
    expect(claude.title).toContain('Claude Code 2.1.358, up to date');

    act(() => {
      own.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body }));
      vi.advanceTimersByTime(200);
    });
    const card = document.querySelector('.ca-usage-popover.has-buttons')!;
    expect(card.querySelector('.ca-cli-update-title')?.textContent).toBe('Codex 0.180.0 is out');
    expect(card.querySelector('.ca-cli-update-text')?.textContent).toContain('The update covers codex-work too.');
    act(() => card.querySelector<HTMLButtonElement>('.ca-cli-update button')!.click());
    expect(onUpdate).toHaveBeenCalledExactlyOnceWith('codex', 'codex');
    act(() => void vi.advanceTimersByTime(200));
    expect(document.querySelector('.ca-usage-popover')).toBeNull();
  });

  it('marks nothing before the versions are read, or where the newest isn’t known', () => {
    const host = mountBar([codex('codex')], undefined, { list: [version('codex', { latest: null, outdated: false, note: 'Couldn’t read it.' })] });
    expect(host.querySelector('.ca-uchip-update')).toBeNull();
    expect(chips(host)[0].title).toContain('Codex 0.177.3 ·');
    cleanup?.();
    cleanup = null;
    expect(mountBar([codex('codex')]).querySelector('.ca-uchip-update')).toBeNull();
  });
});
