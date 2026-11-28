// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { act, engine, press, settle } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import type { ConfigView, SetupView } from '../types';
import { SetupDialog } from './SetupDialog';

const VIEW: SetupView = {
  accounts: [],
  folders: [
    { path: '~/code', exists: true, repos: 4, worked: 2, scanned: true },
    { path: '~/projects', exists: true, repos: 1, worked: 0, scanned: false },
  ],
};

const CONFIG: ConfigView = {
  path: '~/.config/codealong/config.toml',
  text: '',
  error: null,
  config: { scan: ['~/code'], apps: { terminal: 'ghostty', editor: 'cursor' }, accounts: [] } as unknown as ConfigView['config'],
  terminals: [{ id: 'ghostty', name: 'Ghostty' }],
  editors: [{ id: 'cursor', name: 'Cursor' }],
  defaultShortcuts: {},
} as unknown as ConfigView;

async function openFoldersStep(onClose = () => {}) {
  engine.answer('setup_view', VIEW);
  engine.answer('get_config', CONFIG);
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(<SetupDialog onClose={onClose} onDone={() => {}} onSettings={() => {}} now={Date.now()} />));
  await settle();
  const btn = (label: string) => [...el.querySelectorAll('button')].find((b) => b.textContent?.trim() === label);
  act(() => btn('Next')?.click());
  await settle();
  return { el, root, btn };
}

describe('SetupDialog folder picker', () => {
  it('opens the native folder picker from Add folder…, adds picked folders ticked, and keeps the dialog locked while picking', async () => {
    let closed = 0;
    const { el, root, btn } = await openFoldersStep(() => {
      closed += 1;
    });
    expect(el.querySelector('.ca-setup-add input')).toBeNull();

    let resolvePick!: (paths: string[]) => void;
    engine.answer('pick_folders', () => new Promise<string[]>((resolve) => (resolvePick = resolve)));

    const addBtn = btn('Add folder…')!;
    expect(addBtn.disabled).toBe(false);
    act(() => addBtn.click());
    await settle();

    // While the native picker is up, the dialog is locked against a second picker, checkbox toggles, or Escape.
    expect(addBtn.disabled).toBe(true);
    expect(btn('Next')?.disabled).toBe(true);
    expect([...el.querySelectorAll<HTMLInputElement>('.ca-setup-row input')].every((i) => i.disabled)).toBe(true);
    press('Esc');
    expect(closed).toBe(0);
    expect(engine.sent('pick_folders')).toHaveLength(1);

    act(() => resolvePick(['~/src/', '~/projects']));
    await settle();

    expect(addBtn.disabled).toBe(false);
    expect([...el.querySelectorAll<HTMLInputElement>('.ca-setup-row input')].every((i) => !i.disabled)).toBe(true);
    const rows = [...el.querySelectorAll('.ca-setup-row')];
    const labels = rows.map((r) => r.querySelector('.ca-setup-label')?.textContent?.trim());
    expect(labels).toEqual(['~/code', '~/projects', '~/src']);
    const checked = (path: string) => rows.find((r) => r.textContent?.includes(path))?.querySelector('input')?.checked;
    expect(checked('~/src')).toBe(true);
    expect(checked('~/projects')).toBe(true);

    // Cancelling leaves the list as it was.
    engine.answer('pick_folders', []);
    act(() => addBtn.click());
    await settle();
    expect(el.querySelectorAll('.ca-setup-row')).toHaveLength(3);

    // An error from the picker shows in the dialog and unlocks the button.
    engine.answer('pick_folders', () => Promise.reject(new Error('picker failed')));
    act(() => addBtn.click());
    await settle();
    expect(el.querySelector('.ca-setup-error')?.textContent).toContain('picker failed');
    expect(addBtn.disabled).toBe(false);

    act(() => root.unmount());
    el.remove();
  });
});
