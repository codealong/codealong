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
