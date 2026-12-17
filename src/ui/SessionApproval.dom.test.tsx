// @vitest-environment jsdom
import { act, engine, settle } from '../testing/dom';
import { afterEach, describe, expect, it } from 'vitest';
import { createRoot, type Root } from 'react-dom/client';
import * as fx from '../testing/fixtures';
import type { Pending } from '../types';
import { Approval } from './SessionApproval';

let root: Root | null = null;
let host: HTMLDivElement | null = null;

afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
  root = null;
  host = null;
});

function mount(el: React.ReactElement): HTMLDivElement {
  host = document.body.appendChild(document.createElement('div'));
  root = createRoot(host);
  act(() => root!.render(el));
  return host;
}

// A button by its words, before any keys it shows (Deny ⌘⌫).
const button = (el: HTMLElement, words: string) => [...el.querySelectorAll('button')].find((b) => b.textContent?.trim().startsWith(words));

// Codex's ChatGPT apps ask you to reconnect one with a link to open, which codex-acp passes on as
// a call to allow. Its Allow told Codex you'd been there and opened nothing, and Codex had its
// agent try the call again at once, into the same ask (2026-12-17). The box opens the link first,
// in the session's account's browser profile, and Continue then tells its agent.
describe('a link an MCP server asks you to open', () => {
  const url = 'https://chatgpt.com/apps/northwind/asdk_app_1';
  const pending = { id: 'elicitation-e1', label: 'Reconnect Northwind on ChatGPT to restore access for this request.', input: url, cannot: null, link: url, instance: 7 } as Pending;
  const codex = fx.session({ key: 'codex:codex-work:t1', harness: 'codex', account: 'codex-work', hosted: true, status: 'needs' });

  it('opens in the account’s profile before anything is answered, then Continue allows it', async () => {
    engine.answer('session_pending', () => pending);
    engine.answer('session_answer', () => 'Told its agent you’ve opened the link: it tries again.');
    const el = mount(<Approval session={codex} terminal="Ghostty" onOpen={() => {}} />);
    await settle();
    await settle();
    expect(el.querySelector('.ca-approval-label')?.textContent).toBe(pending.label);
    expect(button(el, 'Continue')).toBeUndefined();
    act(() => button(el, 'Open link')!.click());
    await settle();
    expect(engine.sent('open_url')).toEqual([{ url, account: 'codex-work' }]);
    expect(engine.sent('session_answer')).toHaveLength(0);
    // Open, it says how to go on, and can be opened again.
    expect(button(el, 'Open link')).toBeUndefined();
    act(() => button(el, 'Open again')!.click());
    await settle();
    expect(engine.sent('open_url')).toHaveLength(2);
    act(() => button(el, 'Continue')!.click());
    await settle();
    expect(engine.sent('session_answer')).toEqual([expect.objectContaining({ key: codex.key, id: pending.id, answer: 'allow' })]);
  });

  it('stays to be opened when the link didn’t open, saying why', async () => {
    engine.answer('session_pending', () => pending);
    engine.answer('open_url', () => {
      throw new Error('Couldn’t open it.');
    });
    const el = mount(<Approval session={codex} terminal="Ghostty" onOpen={() => {}} />);
    await settle();
    await settle();
    act(() => button(el, 'Open link')!.click());
    await settle();
    expect(button(el, 'Continue')).toBeUndefined();
    expect(el.querySelector('.ca-composer-note.is-error')?.textContent).toContain('Couldn’t open it.');
    expect(engine.sent('session_answer')).toHaveLength(0);
  });

  it('is denied as any call is', async () => {
    engine.answer('session_pending', () => pending);
    engine.answer('session_answer', () => 'Denied.');
    const el = mount(<Approval session={codex} terminal="Ghostty" onOpen={() => {}} />);
    await settle();
    await settle();
    act(() => button(el, 'Deny')!.click());
    await settle();
    expect(engine.sent('session_answer')).toEqual([expect.objectContaining({ id: pending.id, answer: 'deny' })]);
    expect(engine.sent('open_url')).toHaveLength(0);
  });
});
