// @vitest-environment jsdom
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../../testing/dom';
import type { Config, ConfigView, StartAccount } from '../../types';
import { Dialog } from '../primitives';
import { SettingsDialog } from '../SettingsDialog';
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
    decisions: { models: [] },
    boundaries: [{ name: 'authorized', accounts: ['claude'], require_commercial: true }],
    routing: {
      auto: 'personal',
      groups: [
        { name: 'personal', strategy: 'usage', members: [{ account: 'codex', model: '', effort: '' }] },
        { name: 'authorized', strategy: 'usage', members: [{ account: 'claude', model: '', effort: '' }] },
      ],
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

function configView(cfg: Config): ConfigView {
  return {
    config: cfg,
    text: '',
    path: '~/Library/Application Support/Codealong/config.toml',
    error: null,
    terminals: [],
    editors: [],
    browsers: [],
    chromeProfiles: [],
    reviewPrompt: '',
    sounds: [],
    defaultShortcuts: {},
    tmuxInstalled: false,
    holdsSessions: [],
    asideInstalled: false,
    asideProfiles: [],
  } as unknown as ConfigView;
}

function button(label: string, within: ParentNode = document): HTMLButtonElement {
  const found = Array.from(within.querySelectorAll<HTMLButtonElement>('button')).find((b) => b.textContent?.trim() === label);
  if (!found) throw new Error(`button not found: ${label}`);
  return found;
}

function renderRouting(saveImpl: (next: Config) => Promise<boolean>, initialError: string | null = null, initial: () => Config = baseConfig) {
  engine.answer('start_options', [startAccount('claude', 'claude'), startAccount('codex', 'codex')]);
  const onSettingsClose = vi.fn();
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);

  function Harness() {
    const [cfg, setCfg] = useState(initial);
    const [error, setError] = useState<string | null>(initialError);
    const onSave = async (next: Config): Promise<boolean> => {
      setError(null);
      const ok = await saveImpl(next);
      if (ok) {
        setCfg(next);
      } else {
        setError('Routing group authorized shares the name of boundary authorized, so its members must all belong to that boundary.');
      }
      return ok;
    };
    return (
      <Dialog className="ca-settings" title="Settings" onClose={onSettingsClose} foot={<button type="button">Done</button>}>
        <RoutingPane cfg={cfg} disabled={false} onSave={onSave} usage={[]} now={1_700_000_000_000} saveError={error} onClearError={() => setError(null)} />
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

function renderRealSettings(saveError?: string) {
  const cfg = baseConfig();
  engine.answer('get_config', configView(cfg));
  engine.answer('start_options', [startAccount('claude', 'claude'), startAccount('codex', 'codex')]);
  engine.answer('save_config', () => {
    if (saveError) throw new Error(saveError);
    return undefined;
  });
  const onClose = vi.fn();
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  act(() => {
    root.render(
      <SettingsDialog
        section="routing"
        onSection={() => {}}
        focus={null}
        usage={[]}
        apps={{ terminal: 'Ghostty', editor: 'Zed' }}
        theme="light"
        onPickTheme={() => {}}
        now={1_700_000_000_000}
        onClose={onClose}
        onOpenConfig={() => {}}
        lanes={[]}
        teamFiles={[]}
      />,
    );
  });
  unmount = () => {
    act(() => root.unmount());
    host.remove();
  };
  return { host, onClose };
}

describe('RoutingPane group modal', () => {
  it('tags routing groups whose members all belong to a boundary', async () => {
    renderRouting(async () => true);
    await settle();
    const card = (name: string) => Array.from(document.querySelectorAll<HTMLElement>('.ca-ucard')).find((c) => c.querySelector('.ca-ucard-name')?.textContent === name)!;
    expect(card('authorized').querySelector('.ca-tag')?.textContent).toBe('In boundary: authorized');
    expect(Array.from(card('personal').querySelectorAll('.ca-tag')).map((t) => t.textContent)).toEqual(['New sessions (Auto)']);
  });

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
    expect(document.querySelector('.ca-settings .ca-routingdlg')).toBeNull();

    const adder = Array.from(modal!.querySelectorAll<HTMLButtonElement>('.ca-modelmenu-chip')).find((b) => b.textContent?.includes('Add account'));
    expect(adder).toBeDefined();
    act(() => adder!.click());
    await settle();
    const claudeOpt = Array.from(modal!.querySelectorAll<HTMLButtonElement>('.ca-picker-opt')).find((o) => o.closest('.ca-picker-section')?.textContent?.includes('claude'));
    expect(claudeOpt).toBeDefined();
    act(() => claudeOpt!.click());

    act(() => button('Save group', modal!).click());
    await settle();

    expect(saved).toHaveLength(1);
    expect(saved[0].routing?.groups?.[0].members?.map((m) => m.account)).toEqual(['codex', 'claude']);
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
    const claudeOpt = Array.from(modal.querySelectorAll<HTMLButtonElement>('.ca-picker-opt')).find((o) => o.closest('.ca-picker-section')?.textContent?.includes('claude'))!;
    act(() => claudeOpt.click());

    act(() => button('Save group', modal).click());
    await settle();

    const stillOpen = document.querySelector<HTMLFormElement>('.ca-routingdlg');
    expect(stillOpen).not.toBeNull();
    expect(stillOpen!.querySelectorAll('.ca-routing-member-start')).toHaveLength(2);
    expect(stillOpen!.querySelector('[role="alert"]')?.textContent).toContain('shares the name of boundary');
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

  it('keeps Tab, Shift+Tab, and Cmd+F inside the routing modal rather than Settings behind it', async () => {
    renderRealSettings();
    await settle();

    act(() => button('Edit').click());
    await settle();
    const modal = document.querySelector<HTMLFormElement>('.ca-routingdlg')!;
    const settings = document.querySelector<HTMLElement>('.ca-settings')!;
    const search = settings.querySelector<HTMLInputElement>('input[aria-label="Search settings"]')!;

    const rect = [new DOMRect(10, 10, 80, 24)] as unknown as DOMRectList;
    for (const el of document.querySelectorAll<HTMLElement>('button, input, select, textarea, a[href], [tabindex]')) {
      el.getClientRects = () => rect;
    }

    const nameInput = modal.querySelector<HTMLInputElement>('input')!;
    const closeBtn = modal.querySelector<HTMLButtonElement>('button[aria-label="Close"]')!;
    const saveBtn = button('Save group', modal);

    act(() => {
      saveBtn.focus();
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }));
    });
    expect(document.activeElement).toBe(closeBtn);
    expect(settings.contains(document.activeElement)).toBe(false);

    act(() => {
      closeBtn.focus();
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', shiftKey: true, bubbles: true, cancelable: true }));
    });
    expect(document.activeElement).toBe(saveBtn);

    act(() => {
      nameInput.focus();
      const ev = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true });
      document.dispatchEvent(ev);
      expect(ev.defaultPrevented).toBe(false);
    });
    expect(document.activeElement).toBe(nameInput);

    act(() => {
      nameInput.focus();
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'f', metaKey: true, bubbles: true, cancelable: true }));
    });
    expect(document.activeElement).not.toBe(search);
    expect(document.querySelector('.ca-routingdlg')).not.toBeNull();
  });

  it('pins a non-modal Settings save error outside the scrollable pane above the footer', async () => {
    renderRealSettings('Cannot save config.');
    await settle();

    const pane = document.querySelector<HTMLElement>('.ca-settings-pane')!;
    const remove = button('Remove', pane);
    act(() => remove.click());
    await settle();

    const settings = document.querySelector<HTMLElement>('.ca-settings')!;
    const alert = settings.querySelector<HTMLElement>('.ca-settings-error[role="alert"]');
    expect(alert).not.toBeNull();
    expect(alert!.textContent).toContain('Cannot save config');
    expect(pane.contains(alert)).toBe(false);
    expect(alert!.nextElementSibling?.classList.contains('ca-dialog-foot')).toBe(true);
  });
});
