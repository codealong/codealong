// @vitest-environment jsdom
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, settle } from '../../testing/dom';
import type { Config, SignIn } from '../../types';
import { Dialog } from '../primitives';
import { BoundariesPane } from './BoundariesPane';

HTMLElement.prototype.scrollIntoView ??= () => {};

let unmount: (() => void) | null = null;
afterEach(() => {
  unmount?.();
  unmount = null;
});

function baseConfig(): Config {
  return {
    accounts: [
      { name: 'claude', harness: 'claude', home: '~/.claude', disabled: false },
      { name: 'claude-work', harness: 'claude', home: '~/.claude-work', disabled: false },
      { name: 'codex-work', harness: 'codex', home: '~/.codex-work', disabled: false },
    ],
    projects: [],
    decisions: { models: [{ name: 'luna', provider: 'openai', model: 'gpt-6-luna' }] },
    boundaries: [
      { name: 'authorized', accounts: ['claude-work', 'codex-work'], require_commercial: true, decisions: 'jev' },
    ],
    routing: { auto: '', groups: [] },
  } as unknown as Config;
}

function button(label: string, within: ParentNode = document): HTMLButtonElement {
  const found = Array.from(within.querySelectorAll<HTMLButtonElement>('button')).find((b) => b.textContent?.trim() === label);
  if (!found) throw new Error(`button not found: ${label}`);
  return found;
}

function renderBoundaries(saveImpl: (next: Config) => Promise<boolean>, signIns: SignIn[] = [], initial: () => Config = baseConfig) {
  const onSettingsClose = vi.fn();
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);

  function Harness() {
    const [cfg, setCfg] = useState(initial);
    const [error, setError] = useState<string | null>(null);
    const onSave = async (next: Config): Promise<boolean> => {
      setError(null);
      const ok = await saveImpl(next);
      if (ok) setCfg(next);
      else setError('claude-work is in two boundaries');
      return ok;
    };
    return (
      <Dialog className="ca-settings" title="Settings" onClose={onSettingsClose} foot={<button type="button">Done</button>}>
        <BoundariesPane cfg={cfg} disabled={false} onSave={onSave} signIns={signIns} saveError={error} onClearError={() => setError(null)} />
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

describe('BoundariesPane', () => {
  it('renders cards with plan, decisions, emblems tags and non-qualifying warnings', async () => {
    const signIns: SignIn[] = [
      { account: 'claude-work', email: null, organization: null, organizationName: null, plan: 'team', commercial: true, verified: true, asOf: 1 },
      { account: 'codex-work', email: null, organization: null, organizationName: null, plan: 'plus', commercial: false, verified: true, asOf: 1 },
    ];
    renderBoundaries(async () => true, signIns);
    await settle();

    const card = document.querySelector<HTMLElement>('.ca-ucard')!;
    expect(card.querySelector('.ca-ucard-name')?.textContent).toBe('authorized');
    expect(card.querySelector('.ca-ucard-plan')?.textContent).toBe('claude-work, codex-work');
    expect(Array.from(card.querySelectorAll('.ca-tag')).map((t) => t.textContent)).toEqual(['Commercial only']);
    expect(Array.from(card.querySelectorAll('.ca-kv dd')).map((d) => d.textContent)).toEqual(['jev', 'auto']);
    expect(card.querySelector('.ca-acct-note')?.textContent).toContain('codex-work is signed in on a plus plan');
  });

  it('creates a non-commercial boundary while disabling accounts already in another boundary', async () => {
    const saved: Config[] = [];
    renderBoundaries(async (next) => {
      saved.push(next);
      return true;
    });
    await settle();

    act(() => button('Add boundary').click());
    const modal = document.querySelector<HTMLFormElement>('.ca-routingdlg')!;
    const nameInput = modal.querySelector<HTMLInputElement>('input[placeholder="authorized"]')!;
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(nameInput, 'personal');
      nameInput.dispatchEvent(new Event('input', { bubbles: true }));
    });

    const checks = Array.from(modal.querySelectorAll<HTMLInputElement>('input[type="checkbox"]'));
    // First 3 checkboxes are accounts (claude, claude-work, codex-work); 4th is require_commercial.
    expect(checks[0].disabled).toBe(false);
    expect(checks[1].disabled).toBe(true);
    expect(checks[2].disabled).toBe(true);
    expect(modal.textContent).toContain('claude-work (in authorized)');

    // Check `claude` and uncheck `require_commercial`.
    act(() => checks[0].click());
    act(() => checks[3].click());

    // Pick Emoji for emblems and Luna for decisions.
    const selects = Array.from(modal.querySelectorAll<HTMLSelectElement>('select'));
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value')!.set!.call(selects[0], 'luna');
      selects[0].dispatchEvent(new Event('change', { bubbles: true }));
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value')!.set!.call(selects[1], 'emoji');
      selects[1].dispatchEvent(new Event('change', { bubbles: true }));
    });

    act(() => button('Add boundary', modal).click());
    await settle();

    expect(saved).toHaveLength(1);
    expect(saved[0].boundaries?.[1]).toEqual({
      name: 'personal',
      accounts: ['claude'],
      require_commercial: false,
      decisions: 'luna',
      emblems: 'emoji',
    });
    expect(document.querySelector('.ca-routingdlg')).toBeNull();
  });

  it('offers drawing accounts inside the boundary for Session emblems and edits existing boundaries', async () => {
    const saved: Config[] = [];
    renderBoundaries(async (next) => {
      saved.push(next);
      return true;
    });
    await settle();

    act(() => button('Edit').click());
    const modal = document.querySelector<HTMLFormElement>('.ca-routingdlg')!;
    const selects = Array.from(modal.querySelectorAll<HTMLSelectElement>('select'));
    const emblemOpts = Array.from(selects[1].options).map((o) => o.value);
    expect(emblemOpts).toEqual(['', 'codex-work', 'emoji', 'none']);

    act(() => {
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value')!.set!.call(selects[1], 'codex-work');
      selects[1].dispatchEvent(new Event('change', { bubbles: true }));
    });
    act(() => button('Save boundary', modal).click());
    await settle();

    expect(saved[0].boundaries?.[0]).toMatchObject({ name: 'authorized', emblems: 'codex-work' });
  });

  it('keeps what only config.toml sets when a boundary is edited, and gives a new one none of it', async () => {
    const saved: Config[] = [];
    const linked = () => {
      const cfg = baseConfig();
      return { ...cfg, boundaries: cfg.boundaries?.map((b) => ({ ...b, session_link: true, emblems: 'emoji' })) };
    };
    renderBoundaries(async (next) => {
      saved.push(next);
      return true;
    }, [], linked);
    await settle();

    act(() => button('Edit').click());
    const modal = document.querySelector<HTMLFormElement>('.ca-routingdlg')!;
    const emblems = modal.querySelectorAll<HTMLSelectElement>('select')[1];
    const name = modal.querySelector<HTMLInputElement>('input[placeholder="authorized"]')!;
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value')!.set!.call(emblems, '');
      emblems.dispatchEvent(new Event('change', { bubbles: true }));
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(name, 'work');
      name.dispatchEvent(new Event('input', { bubbles: true }));
    });
    act(() => button('Save boundary', modal).click());
    await settle();

    // Set back to its default here, the emblems line does go.
    expect(saved[0].boundaries).toEqual([
      { name: 'work', accounts: ['claude-work', 'codex-work'], require_commercial: true, decisions: 'jev', session_link: true },
    ]);

    act(() => button('Add boundary').click());
    const added = document.querySelector<HTMLFormElement>('.ca-routingdlg')!;
    const fresh = added.querySelector<HTMLInputElement>('input[placeholder="authorized"]')!;
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(fresh, 'personal');
      fresh.dispatchEvent(new Event('input', { bubbles: true }));
    });
    act(() => added.querySelector<HTMLInputElement>('input[type="checkbox"]')!.click());
    act(() => button('Add boundary', added).click());
    await settle();
    expect(saved[1].boundaries?.[1]).not.toHaveProperty('session_link');
  });

  it('closes only the boundary modal on Escape and keeps it open on save error', async () => {
    const { onSettingsClose } = renderBoundaries(async () => false);
    await settle();

    act(() => button('Edit').click());
    const modal = document.querySelector<HTMLFormElement>('.ca-routingdlg')!;
    act(() => button('Save boundary', modal).click());
    await settle();

    expect(document.querySelector('.ca-routingdlg [role="alert"]')?.textContent).toContain('two boundaries');

    act(() => {
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });
    expect(document.querySelector('.ca-routingdlg')).toBeNull();
    expect(onSettingsClose).not.toHaveBeenCalled();
  });

  it('sets a per-boundary privacy override and clears it back to inherit default', async () => {
    const saved: Config[] = [];
    renderBoundaries(async (next) => {
      saved.push(next);
      return true;
    });
    await settle();

    // Inheriting global default hides the Privacy row on the boundary card.
    expect(document.querySelector('.ca-ucard')?.textContent).not.toContain('Privacy');

    act(() => button('Edit').click());
    const modal = document.querySelector<HTMLFormElement>('.ca-routingdlg')!;
    const privacySelect = modal.querySelectorAll<HTMLSelectElement>('select')[2];
    expect(Array.from(privacySelect.options).map((o) => o.value)).toEqual(['', 'off', 'no-training', 'private', 'no-telemetry', 'strict']);
    expect(privacySelect.options[0].textContent).toBe('Inherit default (Private)');

    act(() => {
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value')!.set!.call(privacySelect, 'strict');
      privacySelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    act(() => button('Save boundary', modal).click());
    await settle();

    expect(saved[0].boundaries?.[0]).toMatchObject({ name: 'authorized', privacy: 'strict' });
    expect(document.querySelector('.ca-ucard')?.textContent).toContain('PrivacyStrict');

    // Reset back to inherit default and verify the privacy key is dropped.
    act(() => button('Edit').click());
    const modal2 = document.querySelector<HTMLFormElement>('.ca-routingdlg')!;
    const privacySelect2 = modal2.querySelectorAll<HTMLSelectElement>('select')[2];
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value')!.set!.call(privacySelect2, '');
      privacySelect2.dispatchEvent(new Event('change', { bubbles: true }));
    });
    act(() => button('Save boundary', modal2).click());
    await settle();

    expect(saved[1].boundaries?.[0]).not.toHaveProperty('privacy');
    expect(document.querySelector('.ca-ucard')?.textContent).not.toContain('Privacy');
  });

  it('selects and clears project teams allowed to share a boundary', async () => {
    const saved: Config[] = [];
    const withProjects = () => ({
      ...baseConfig(),
      projects: [
        { name: 'Northwind', repos: ['github.com/northwind/*'], folders: [] },
        { name: 'Atlas', repos: ['github.com/atlas/*'], folders: [] },
      ],
    }) as unknown as Config;
    renderBoundaries(async (next) => {
      saved.push(next);
      return true;
    }, [], withProjects);
    await settle();

    expect(document.querySelector('.ca-ucard')?.textContent).not.toContain('Team sharing');

    act(() => button('Edit').click());
    const modal = document.querySelector<HTMLFormElement>('.ca-routingdlg')!;
    const teamCheck = (name: string) =>
      Array.from(modal.querySelectorAll<HTMLLabelElement>('label.ca-check'))
        .find((l) => l.textContent?.trim() === name)!
        .querySelector<HTMLInputElement>('input[type="checkbox"]')!;
    act(() => teamCheck('Northwind').click());
    act(() => button('Save boundary', modal).click());
    await settle();

    expect(saved[0].boundaries?.[0]).toMatchObject({ name: 'authorized', share_teams: ['Northwind'] });
    expect(document.querySelector('.ca-ucard')?.textContent).toContain('Team sharingNorthwind');

    // Clearing all teams drops the share_teams field cleanly.
    act(() => button('Edit').click());
    const modal2 = document.querySelector<HTMLFormElement>('.ca-routingdlg')!;
    const clearCheck = Array.from(modal2.querySelectorAll<HTMLLabelElement>('label.ca-check'))
      .find((l) => l.textContent?.trim() === 'Northwind')!
      .querySelector<HTMLInputElement>('input[type="checkbox"]')!;
    act(() => clearCheck.click());
    act(() => button('Save boundary', modal2).click());
    await settle();

    expect(saved[1].boundaries?.[0]).not.toHaveProperty('share_teams');
    expect(document.querySelector('.ca-ucard')?.textContent).not.toContain('Team sharing');
  });

  it('asks you to send its messages to your other machines only once you turn that on', async () => {
    const saved: Config[] = [];
    renderBoundaries(async (next) => {
      saved.push(next);
      return true;
    });
    await settle();
    const flip = async () => {
      act(() => button('Edit').click());
      const modal = document.querySelector<HTMLFormElement>('.ca-routingdlg')!;
      const check = Array.from(modal.querySelectorAll<HTMLLabelElement>('label.ca-check'))
        .find((l) => l.textContent?.includes('messages there'))!
        .querySelector<HTMLInputElement>('input[type="checkbox"]')!;
      const was = check.checked;
      act(() => check.click());
      act(() => button('Save boundary', modal).click());
      await settle();
      return was;
    };
    expect(await flip()).toBe(false);
    expect(saved[0].boundaries?.[0]).toMatchObject({ send_to_machines: true });
    expect(await flip()).toBe(true);
    expect(saved[1].boundaries?.[0]).not.toHaveProperty('send_to_machines');
  });

  it('lists unconfigured share_teams entries so they can be cleared in Settings', async () => {
    const saved: Config[] = [];
    const withStale = () => ({
      ...baseConfig(),
      projects: [],
      boundaries: [
        { name: 'authorized', accounts: ['claude-work'], require_commercial: true, share_teams: ['Ghost'] },
      ],
    }) as unknown as Config;
    renderBoundaries(async (next) => {
      saved.push(next);
      return true;
    }, [], withStale);
    await settle();

    act(() => button('Edit').click());
    const modal = document.querySelector<HTMLFormElement>('.ca-routingdlg')!;
    const stale = Array.from(modal.querySelectorAll<HTMLLabelElement>('label.ca-check'))
      .find((l) => l.textContent?.trim() === 'Ghost (not configured)')!
      .querySelector<HTMLInputElement>('input[type="checkbox"]')!;
    expect(stale.checked).toBe(true);
    act(() => stale.click());
    act(() => button('Save boundary', modal).click());
    await settle();

    expect(saved[0].boundaries?.[0]).not.toHaveProperty('share_teams');
  });
});
