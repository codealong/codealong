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
    routing: {
      auto: 'personal',
      groups: [
        { name: 'personal', strategy: 'usage', members: [{ account: 'claude', model: '', effort: '' }] },
        { name: 'authorized', strategy: 'usage', members: [{ account: 'claude', model: '', effort: '' }], boundary: true },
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
        setError("kestrel-team is in two boundary groups, northwind and orbit, and neither has all of the other's members: one boundary group can sit inside another, every one of its members in it, but not partly overlap it.");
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
  it('says a boundary group inside another goes by that one’s decision model, and saves it naming none', async () => {
    const nested = () => {
      const cfg = baseConfig();
      const member = (account: string) => ({ account, model: '', effort: '' });
      cfg.routing!.groups = [
        // Its own line, written by hand, which config check turns down: the form takes it out.
        { name: 'vault-claude', strategy: 'usage', members: [member('claude')], boundary: true, decisions: 'luna' },
        { name: 'vault', strategy: 'usage', members: [member('claude'), member('codex')], boundary: true, decisions: 'none' },
      ];
      return cfg;
    };
    const saved: Config[] = [];
    renderRouting(
      async (next) => {
        saved.push(next);
        return true;
      },
      null,
      nested,
    );
    await settle();
    const card = (name: string) => Array.from(document.querySelectorAll<HTMLElement>('.ca-ucard')).find((c) => c.querySelector('.ca-ucard-name')?.textContent === name)!;
    expect(card('vault-claude').querySelector('.ca-tag')?.textContent).toBe('Boundary inside vault · decisions: none');
    expect(card('vault').querySelector('.ca-tag')?.textContent).toBe('Boundary · decisions: none');
    const decisionField = () => Array.from(document.querySelectorAll<HTMLElement>('.ca-routingdlg .ca-field')).find((f) => f.querySelector(':scope > span')?.textContent === 'Decision model');

    act(() => button('Edit', card('vault-claude')).click());
    expect(decisionField()?.querySelector('select')).toBeNull();
    expect(decisionField()?.textContent).toContain('the decision model of vault, the boundary group it’s inside (none)');
    // Its own line differs from vault's: until it's out, none, and saving takes it out.
    expect(decisionField()?.textContent).toContain('Its own line in config.toml says luna, which config check turns down: until it’s out they go to no model, and saving the group takes it out.');
    expect(decisionField()?.textContent).not.toContain('To keep them from every model');
    act(() => button('Save group', document.querySelector('.ca-routingdlg')!).click());
    await settle();
    expect(saved[0].routing?.groups?.[0]).toEqual({ ...nested().routing!.groups![0], decisions: undefined });
    expect(saved[0].routing?.groups?.[0].decisions).toBeUndefined();

    act(() => button('Edit', card('vault')).click());
    expect(decisionField()?.querySelector('select')?.value).toBe('none');
  });

  it('says that saving an inner group whose own line says none lets the outer one’s model read it', async () => {
    const member = (account: string) => ({ account, model: '', effort: '' });
    const nested = () => {
      const cfg = baseConfig();
      cfg.routing!.groups = [
        { name: 'vault-claude', strategy: 'usage', members: [member('claude')], boundary: true, decisions: 'none' },
        { name: 'vault', strategy: 'usage', members: [member('claude'), member('codex')], boundary: true },
      ];
      return cfg;
    };
    const saved: Config[] = [];
    renderRouting(
      async (next) => {
        saved.push(next);
        return true;
      },
      null,
      nested,
    );
    await settle();
    const card = Array.from(document.querySelectorAll<HTMLElement>('.ca-ucard')).find((c) => c.querySelector('.ca-ucard-name')?.textContent === 'vault-claude')!;
    act(() => button('Edit', card).click());
    const modal = document.querySelector<HTMLFormElement>('.ca-routingdlg')!;
    const note = Array.from(modal.querySelectorAll<HTMLElement>('.ca-field')).find((f) => f.querySelector(':scope > span')?.textContent === 'Decision model')?.textContent ?? '';
    expect(note).toContain('(jev): change it there.');
    expect(note).toContain('Its own line in config.toml says none, which config check turns down: until it’s out they go to no model, and saving the group takes it out.');
    expect(note).toContain('To keep them from every model, set vault’s to none first.');
    act(() => button('Save group', modal).click());
    await settle();
    expect(saved[0].routing?.groups?.[0].decisions).toBeUndefined();
  });

  it('sets the outer group to the model an inner group names, keeping the inner group’s line', async () => {
    const member = (account: string) => ({ account, model: '', effort: '' });
    const nested = () => {
      const cfg = baseConfig();
      cfg.routing!.groups = [
        { name: 'vault-claude', strategy: 'usage', members: [member('claude')], boundary: true, decisions: 'none' },
        { name: 'vault', strategy: 'usage', members: [member('claude'), member('codex')], boundary: true },
      ];
      return cfg;
    };
    const saved: Config[] = [];
    renderRouting(
      async (next) => {
        saved.push(next);
        return true;
      },
      null,
      nested,
    );
    await settle();
    const card = Array.from(document.querySelectorAll<HTMLElement>('.ca-ucard')).find((c) => c.querySelector('.ca-ucard-name')?.textContent === 'vault')!;
    act(() => button('Edit', card).click());
    const modal = document.querySelector<HTMLFormElement>('.ca-routingdlg')!;
    const select = Array.from(modal.querySelectorAll<HTMLElement>('.ca-field')).find((f) => f.querySelector(':scope > span')?.textContent === 'Decision model')!.querySelector('select')!;
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value')!.set!.call(select, 'none');
      select.dispatchEvent(new Event('change', { bubbles: true }));
    });
    act(() => button('Save group', modal).click());
    await settle();
    // Both say none, which config check takes (config.rs `a_boundary_group_may_sit_inside_another`).
    expect(saved[0].routing?.groups?.map((g) => [g.name, g.decisions])).toEqual([
      ['vault-claude', 'none'],
      ['vault', 'none'],
    ]);
  });

  it('says whether a boundary group is inside another by the members being edited', async () => {
    const member = (account: string) => ({ account, model: '', effort: '' });
    const twins = () => {
      const cfg = baseConfig();
      // The same members: the first listed is the outer one.
      cfg.routing!.groups = [
        { name: 'vault', strategy: 'usage', members: [member('claude')], boundary: true, decisions: 'none' },
        { name: 'vault-too', strategy: 'usage', members: [member('claude')], boundary: true },
      ];
      return cfg;
    };
    const saved: Config[] = [];
    renderRouting(
      async (next) => {
        saved.push(next);
        return true;
      },
      null,
      twins,
    );
    await settle();
    const card = Array.from(document.querySelectorAll<HTMLElement>('.ca-ucard')).find((c) => c.querySelector('.ca-ucard-name')?.textContent === 'vault-too')!;
    act(() => button('Edit', card).click());
    const modal = document.querySelector<HTMLFormElement>('.ca-routingdlg')!;
    const decisionField = () => Array.from(modal.querySelectorAll<HTMLElement>('.ca-field')).find((f) => f.querySelector(':scope > span')?.textContent === 'Decision model');
    expect(decisionField()?.textContent).toContain('the decision model of vault');
    expect(decisionField()?.querySelector('select')).toBeNull();

    // codex in, claude out: no longer inside vault, so it picks its own.
    const adder = Array.from(modal.querySelectorAll<HTMLButtonElement>('.ca-modelmenu-chip')).find((b) => b.textContent?.includes('Add account'))!;
    act(() => adder.click());
    await settle();
    const codexOpt = Array.from(modal.querySelectorAll<HTMLButtonElement>('.ca-picker-opt')).find((o) => o.closest('.ca-picker-section')?.textContent?.includes('codex'))!;
    act(() => codexOpt.click());
    act(() => modal.querySelector<HTMLButtonElement>('button[aria-label="Take claude out of the group"]')!.click());
    expect(decisionField()?.querySelector('select')?.value).toBe('jev');
    expect(decisionField()?.textContent).not.toContain('the decision model of vault');
    act(() => button('Save group', modal).click());
    await settle();
    expect(saved[0].routing?.groups?.[1]).toMatchObject({ name: 'vault-too', members: [{ account: 'codex' }], decisions: null });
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

  it('disables the boundary decision-model select while saving is pending', async () => {
    let finish!: (ok: boolean) => void;
    renderRouting(
      () =>
        new Promise<boolean>((resolve) => {
          finish = resolve;
        }),
    );
    await settle();

    const edits = Array.from(document.querySelectorAll<HTMLButtonElement>('button')).filter((b) => b.textContent?.trim() === 'Edit');
    act(() => edits[1].click());
    const modal = document.querySelector<HTMLFormElement>('.ca-routingdlg')!;
    const select = modal.querySelector<HTMLSelectElement>('select');
    expect(select).not.toBeNull();
    expect(select!.matches(':disabled')).toBe(false);

    act(() => button('Save group', modal).click());
    expect(select!.matches(':disabled')).toBe(true);

    act(() => finish(true));
    await settle();
    expect(document.querySelector('.ca-routingdlg')).toBeNull();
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

    // Give focusable elements non-empty rects so tabStops() sees controls in both dialogs.
    const rect = [new DOMRect(10, 10, 80, 24)] as unknown as DOMRectList;
    for (const el of document.querySelectorAll<HTMLElement>('button, input, select, textarea, a[href], [tabindex]')) {
      el.getClientRects = () => rect;
    }

    const nameInput = modal.querySelector<HTMLInputElement>('input')!;
    const closeBtn = modal.querySelector<HTMLButtonElement>('button[aria-label="Close"]')!;
    const saveBtn = button('Save group', modal);

    // Tab from the last stop in the modal wraps to the modal's Close button, not Settings'.
    act(() => {
      saveBtn.focus();
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }));
    });
    expect(document.activeElement).toBe(closeBtn);
    expect(settings.contains(document.activeElement)).toBe(false);

    // Shift+Tab from the first stop wraps to Save group, not Settings' Done button.
    act(() => {
      closeBtn.focus();
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', shiftKey: true, bubbles: true, cancelable: true }));
    });
    expect(document.activeElement).toBe(saveBtn);

    // Tab from an interior stop (nameInput) is not hijacked by Settings' outer focus trap.
    act(() => {
      nameInput.focus();
      const ev = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true });
      document.dispatchEvent(ev);
      expect(ev.defaultPrevented).toBe(false);
    });
    expect(document.activeElement).toBe(nameInput);

    // Cmd+F does not steal focus to Settings' search field behind the modal.
    act(() => {
      nameInput.focus();
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'f', metaKey: true, bubbles: true, cancelable: true }));
    });
    expect(document.activeElement).not.toBe(search);
    expect(document.querySelector('.ca-routingdlg')).not.toBeNull();
  });

  it('pins a non-modal Settings save error outside the scrollable pane above the footer', async () => {
    renderRealSettings("kestrel-team is in two boundary groups, northwind and orbit, and neither has all of the other's members: one boundary group can sit inside another, every one of its members in it, but not partly overlap it.");
    await settle();

    const pane = document.querySelector<HTMLElement>('.ca-settings-pane')!;
    const remove = button('Remove', pane);
    act(() => remove.click());
    await settle();

    const settings = document.querySelector<HTMLElement>('.ca-settings')!;
    const alert = settings.querySelector<HTMLElement>('.ca-settings-error[role="alert"]');
    expect(alert).not.toBeNull();
    expect(alert!.textContent).toContain('two boundary groups');
    expect(pane.contains(alert)).toBe(false);
    expect(alert!.nextElementSibling?.classList.contains('ca-dialog-foot')).toBe(true);
  });
});
