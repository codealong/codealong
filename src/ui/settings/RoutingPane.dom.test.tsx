// @vitest-environment jsdom
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../../testing/dom';
import type { Config, StartAccount } from '../../types';
import { Dialog } from '../primitives';
import { RoutingPane } from './RoutingPane';

HTMLElement.prototype.scrollIntoView ??= () => {};

let unmount: (() => void) | null = null;
afterEach(() => {
  unmount?.();
  unmount = null;
});

function startAccount(name: string, harness: StartAccount['harness']): StartAccount {
  return {
    name,
    harness,
    chosen: null,
    defaultModel: null,
    models: [{ id: 'auto-model', label: 'Model A' }],
    places: [{ place: 'codealong', label: 'Codealong' }],
    unavailable: null,
  };
}

function baseConfig(): Config {
  return {
    accounts: [
      { name: 'claude', harness: 'claude', home: '~/.claude', disabled: false },
      { name: 'codex', harness: 'codex', home: '~/.codex', disabled: false },
    ],
    projects: [],
    routing: {
      auto: 'personal',
      groups: [{ name: 'personal', strategy: 'usage', members: [{ account: 'claude', model: '', effort: '' }] }],
    },
    reviews: {
      auto: false,
      post: 'draft',
      account: '',
      model: '',
      effort: '',
      prompt: '',
      own: { auto: false, account: '', model: '', effort: '', prompt: '', send: false, drafts: false },
    },
  } as unknown as Config;
}

function button(label: string, within: ParentNode = document): HTMLButtonElement {
  const found = Array.from(within.querySelectorAll<HTMLButtonElement>('button')).find((b) => b.textContent?.trim() === label);
  if (!found) throw new Error(`button not found: ${label}`);
  return found;
}

function renderRouting(saveImpl: (next: Config) => Promise<boolean>, initialError: string | null = null) {
  engine.answer('start_options', [startAccount('claude', 'claude'), startAccount('codex', 'codex')]);
  const onSettingsClose = vi.fn();
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);

  function Harness() {
    const [cfg, setCfg] = useState(baseConfig);
    const [error, setError] = useState<string | null>(initialError);
    const onSave = async (next: Config): Promise<boolean> => {
      setError(null);
      const ok = await saveImpl(next);
      if (ok) {
        setCfg(next);
      } else {
        setError('claude-work is in two boundary groups, authorized and authorized-claude; an account can be in one.');
      }
      return ok;
    };
    return (
      <Dialog className="ca-settings" title="Settings" onClose={onSettingsClose} foot={<button type="button">Done</button>}>
        <RoutingPane cfg={cfg} disabled={false} onSave={onSave} usage={[]} now={1_700_000_000_000} signIns={[]} saveError={error} onClearError={() => setError(null)} />
      </Dialog>
    );
  }

  act(() => {
    root.render(<Harness />);
  });
  unmount = () => {
    act(() => root.unmount());
    host.remove();
  };
  return { host, onSettingsClose };
}

describe('RoutingPane group modal', () => {
  it('edits a group in a lifted modal and closes once saving succeeds', async () => {
    const saved: Config[] = [];
    renderRouting(async (next) => {
      saved.push(next);
      return true;
    });
    await settle();

    act(() => button('Edit').click());
    const modal = document.querySelector<HTMLFormElement>('.ca-routingdlg');
    expect(modal).not.toBeNull();
    expect(modal?.querySelector('h2')?.textContent).toBe('Edit personal');
    // The edit form is in the lifted modal, not appended inline inside Settings.
    expect(document.querySelector('.ca-settings .ca-routingdlg')).toBeNull();

    // Add codex from the agent menu and save.
    const adder = Array.from(modal!.querySelectorAll<HTMLButtonElement>('.ca-modelmenu-chip')).find((b) => b.textContent?.includes('Add account'));
    expect(adder).toBeDefined();
    act(() => adder!.click());
    await settle();
    const codexOpt = Array.from(modal!.querySelectorAll<HTMLButtonElement>('.ca-picker-opt')).find((o) => o.closest('.ca-picker-section')?.textContent?.includes('codex'));
    expect(codexOpt).toBeDefined();
    act(() => codexOpt!.click());

    act(() => button('Save group', modal!).click());
    await settle();

    expect(saved).toHaveLength(1);
    expect(saved[0].routing?.groups?.[0].members?.map((m) => m.account)).toEqual(['claude', 'codex']);
    expect(document.querySelector('.ca-routingdlg')).toBeNull();
  });

  it('keeps the modal and draft open with the save error visible when saving fails', async () => {
    renderRouting(async () => false);
    await settle();

    act(() => button('Edit').click());
    const modal = document.querySelector<HTMLFormElement>('.ca-routingdlg')!;
    const adder = Array.from(modal.querySelectorAll<HTMLButtonElement>('.ca-modelmenu-chip')).find((b) => b.textContent?.includes('Add account'))!;
    act(() => adder.click());
    await settle();
    const codexOpt = Array.from(modal.querySelectorAll<HTMLButtonElement>('.ca-picker-opt')).find((o) => o.closest('.ca-picker-section')?.textContent?.includes('codex'))!;
    act(() => codexOpt.click());

    act(() => button('Save group', modal).click());
    await settle();

    // Modal stays open with the added member preserved and the error shown inside it.
    const stillOpen = document.querySelector<HTMLFormElement>('.ca-routingdlg');
    expect(stillOpen).not.toBeNull();
    expect(stillOpen!.querySelectorAll('.ca-routing-member-start')).toHaveLength(2);
    expect(stillOpen!.querySelector('[role="alert"]')?.textContent).toContain('two boundary groups');
  });

  it('closes only the routing group modal on Escape without closing Settings', async () => {
    const { onSettingsClose } = renderRouting(async () => true);
    await settle();

    act(() => button('Edit').click());
    expect(document.querySelector('.ca-routingdlg')).not.toBeNull();

    act(() => {
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });
    expect(document.querySelector('.ca-routingdlg')).toBeNull();
    expect(onSettingsClose).not.toHaveBeenCalled();
  });
});
