// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import * as fx from '../testing/fixtures';
import { readDraft } from '../drafts';
import { Reply } from './SessionReply';

const KEY = '@mini:claude:claude:log';
let cleanup: (() => void) | null = null;

beforeEach(() => {
  localStorage.clear();
  // jsdom has none, and a note on one line (`OneLine`) measures itself with one.
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
  engine.answer('device_start_options', () => ({ accounts: [], codexProjects: [], claudeModels: [] }));
  engine.answer('session_way', () => ({ kind: 'background' }));
  engine.answer('import_attachment', ({ path }: Record<string, unknown>) => {
    if (path === '/tmp/plans') throw new Error('/tmp/plans is a folder. Attach the files in it, or put its path in the text.');
    const name = String(path).split('/').pop()!;
    return name.endsWith('.png') ? { kind: 'image', path: 'images/0123456789abcdef.png', name } : { kind: 'file', path: `files/0123456789abcdef/${name}`, name };
  });
  engine.answer('send_to_session', () => ({ message: 'Sent.', opened: false }));
});
afterEach(() => {
  cleanup?.();
  cleanup = null;
  document.documentElement.className = '';
});

async function box(): Promise<HTMLElement> {
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(<Reply session={fx.session({ key: KEY, live: true })} terminal="Ghostty" onOpen={() => {}} />));
  cleanup = () => {
    act(() => root.unmount());
    el.remove();
  };
  await settle();
  return el;
}

const plus = (el: HTMLElement) => el.querySelector<HTMLButtonElement>('button[aria-label="Attach files"]');
const click = async (button: HTMLButtonElement) => {
  act(() => button.click());
  await settle();
};

describe('the + in a message box', () => {
  it('attaches the files picked, to a session on another machine too, and sends them with what’s written', async () => {
    engine.answer('pick_files', ['/tmp/crash.log', '/tmp/shot.png']);
    const el = await box();
    await click(plus(el)!);
    expect(engine.sent('import_attachment')).toEqual([{ path: '/tmp/crash.log' }, { path: '/tmp/shot.png' }]);
    expect(readDraft(KEY)).toBe('[crash.log](files/0123456789abcdef/crash.log)\n![image](images/0123456789abcdef.png)');
    await click(el.querySelector<HTMLButtonElement>('button[aria-label="Send"]')!);
    expect(engine.sent('send_to_session')).toMatchObject([{ key: KEY, text: '[crash.log](files/0123456789abcdef/crash.log)\n![image](images/0123456789abcdef.png)' }]);
  });

  it('keeps the rest when one can’t be attached, and says why it couldn’t', async () => {
    engine.answer('pick_files', ['/tmp/plans', '/tmp/crash.log']);
    const el = await box();
    await click(plus(el)!);
    expect(readDraft(KEY)).toBe('[crash.log](files/0123456789abcdef/crash.log)');
    expect(el.querySelector('.ca-composer-note.is-error')?.textContent).toContain('/tmp/plans is a folder');
  });

  it('is off while the picker is up, and cancelling it attaches nothing', async () => {
    let cancel = (_: string[]) => {};
    engine.answer('pick_files', () => new Promise<string[]>((resolve) => (cancel = resolve)));
    const el = await box();
    await click(plus(el)!);
    expect(plus(el)!.disabled).toBe(true);
    cancel([]);
    await settle();
    expect(plus(el)!.disabled).toBe(false);
    expect(readDraft(KEY)).toBe('');
  });

  it('says why where the picker couldn’t open', async () => {
    engine.answer('pick_files', () => Promise.reject(new Error('macOS couldn’t open its file picker.')));
    const el = await box();
    await click(plus(el)!);
    expect(el.querySelector('.ca-composer-note.is-error')?.textContent).toContain('couldn’t open its file picker');
    expect(plus(el)!.disabled).toBe(false);
  });

  it('isn’t in the bar or its peek, which a dialog would close', async () => {
    document.documentElement.className = 'is-bar';
    expect(plus(await box())).toBeNull();
    cleanup?.();
    document.documentElement.className = 'is-peek';
    expect(plus(await box())).toBeNull();
  });
});
