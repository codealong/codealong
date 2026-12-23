// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { act } from '../testing/dom';
import { createElement, type ComponentProps } from 'react';
import { createRoot } from 'react-dom/client';
import { EffortFoot } from './StartControls';

const ALL_CODEX_EFFORTS = [
  { id: 'low', label: 'Low' },
  { id: 'medium', label: 'Medium' },
  { id: 'high', label: 'High' },
  { id: 'xhigh', label: 'Extra high' },
  { id: 'max', label: 'Max' },
  { id: 'ultra', label: 'Ultra' },
  { id: 'persistent', label: 'Persistent' },
];

const LUNA_EFFORTS = ALL_CODEX_EFFORTS.slice(0, 5);

describe('EffortFoot', () => {
  function mount(props: ComponentProps<typeof EffortFoot>) {
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => {
      root.render(createElement(EffortFoot, props));
    });
    const buttons = () => Array.from(host.querySelectorAll('button')) as HTMLButtonElement[];
    return {
      buttons,
      said: () => host.querySelector('.ca-effort-said')?.textContent,
      unmount: () => {
        act(() => root.unmount());
        host.remove();
      },
    };
  }

  it('shows the effective supported default when a configured account or harness default is unsupported by the model', () => {
    const account = mount({
      efforts: LUNA_EFFORTS,
      allEfforts: ALL_CODEX_EFFORTS,
      value: null,
      onPick: vi.fn(),
      harness: 'codex',
      model: 'gpt-6-luna',
      defaultEffort: 'persistent',
      defaultEffortFrom: 'account',
      accountName: 'codex',
    });
    expect(account.buttons()[0].textContent).toBe('Default (Max)');
    expect(account.buttons()[0].title).toBe('codex’s default effort in Codealong (Max)');
    account.unmount();

    const harness = mount({
      efforts: LUNA_EFFORTS,
      allEfforts: ALL_CODEX_EFFORTS,
      value: null,
      onPick: vi.fn(),
      harness: 'codex',
      model: 'gpt-6-luna',
      defaultEffort: 'persistent',
      defaultEffortFrom: 'harness',
      accountName: 'codex',
    });
    expect(harness.buttons()[0].textContent).toBe('Default (Max)');
    expect(harness.buttons()[0].title).toBe('Codex’s default effort in Codealong (Max)');
    harness.unmount();
  });

  it('omits the default parenthetical when a native default is unsupported by the model', () => {
    const native = mount({
      efforts: LUNA_EFFORTS,
      allEfforts: ALL_CODEX_EFFORTS,
      value: null,
      onPick: vi.fn(),
      harness: 'codex',
      model: 'gpt-6-luna',
      defaultEffort: 'persistent',
      defaultEffortFrom: 'native',
      accountName: 'codex',
    });
    expect(native.buttons()[0].textContent).toBe('Default');
    expect(native.buttons()[0].title).toBe('The account’s own: config.toml’s model_reasoning_effort, else the model’s');
    native.unmount();
  });

  it('fills its steps up to the level it’s at, or that Default comes to, and picks the one pressed', () => {
    const onPick = vi.fn();
    const at = (value: string | null) => mount({ efforts: LUNA_EFFORTS, allEfforts: ALL_CODEX_EFFORTS, value, onPick, harness: 'codex', model: 'gpt-6-luna', defaultEffort: 'high', defaultEffortFrom: 'account', accountName: 'codex' });
    const filled = (row: ReturnType<typeof mount>) => row.buttons().filter((b) => b.classList.contains('is-in')).map((b) => b.textContent);
    const own = at(null);
    expect([filled(own), own.said()]).toEqual([['Low', 'Medium', 'High'], 'High']);
    own.unmount();
    const low = at('low');
    expect([filled(low), low.said()]).toEqual([['Low'], 'Low']);
    act(() => low.buttons().find((b) => b.textContent === 'Max')!.click());
    act(() => low.buttons()[0].click());
    expect(onPick.mock.calls).toEqual([['max'], [null]]);
    low.unmount();
  });

  it('offers no steps to a model or harness that takes none, and says so', () => {
    const haiku = mount({ efforts: LUNA_EFFORTS, value: null, onPick: vi.fn(), harness: 'claude', model: 'haiku' });
    expect([haiku.buttons().length, haiku.said()]).toEqual([0, 'Haiku takes none']);
    haiku.unmount();
  });

  it('shows Persistent as default and explains autonomous mode on hover when the model supports it', () => {
    const astra = mount({
      efforts: ALL_CODEX_EFFORTS,
      allEfforts: ALL_CODEX_EFFORTS,
      value: null,
      onPick: vi.fn(),
      harness: 'codex',
      model: 'gpt-6.3-astra',
      defaultEffort: 'persistent',
      defaultEffortFrom: 'account',
      accountName: 'codex',
    });
    const btns = astra.buttons();
    expect(btns[0].textContent).toBe('Default (Persistent)');
    const persistent = btns.find((b) => b.textContent === 'Persistent');
    expect(persistent?.title).toBe('Works autonomously on long-running tasks, resting between checks. It can use a great many tokens.');
    astra.unmount();
  });
});
