// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import * as fx from '../testing/fixtures';
import type { Session, StartAccount } from '../types';
import { Reply } from './SessionReply';

// OneLine and Picker use ResizeObserver and scrollIntoView, which jsdom omits.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

const agAccount: StartAccount = {
  name: 'antigravity',
  harness: 'antigravity',
  chosen: null,
  unavailable: null,
  defaultModel: null,
  models: [
    { id: 'gemini-4-neon-high', label: 'Gemini 4 Neon (High)' },
    { id: 'gemini-4-carbon-high', label: 'Gemini 4 Carbon (High)' },
  ],
  efforts: [],
  places: [
    { place: 'codealong', label: 'Codealong', behind: false },
    { place: 'terminal', label: 'Ghostty', behind: false },
  ],
  switchesModel: false,
  switchesEffort: false,
  switchesMidTurn: false,
  switchesInApp: false,
};

const claudeAccount: StartAccount = {
  name: 'claude',
  harness: 'claude',
  chosen: null,
  unavailable: null,
  defaultModel: null,
  models: [
    { id: 'opus', label: 'Opus' },
    { id: 'sonnet', label: 'Sonnet' },
  ],
  efforts: [
    { id: 'low', label: 'Low' },
    { id: 'medium', label: 'Medium' },
    { id: 'high', label: 'High' },
  ],
  places: [
    { place: 'codealong', label: 'Codealong', behind: false },
    { place: 'terminal', label: 'Ghostty', behind: false },
  ],
  switchesModel: true,
  switchesEffort: true,
  switchesMidTurn: true,
  switchesInApp: false,
};

function renderReply(session: Session, way: unknown = { kind: 'hosted' }) {
  engine.answer('start_options', () => ({ accounts: [agAccount, claudeAccount], codexProjects: [], claudeModels: [] }));
  engine.answer('session_way', () => way);
  engine.answer('session_pending', () => null);
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  act(() => {
    root.render(createElement(Reply, { session, terminal: 'Ghostty', onOpen: vi.fn() }));
  });
  return {
    host,
    unmount: () => {
      act(() => root.unmount());
      host.remove();
    },
  };
}

describe('Reply model menu on Codealong-hosted sessions', () => {
  it('keeps models enabled mid-turn for Antigravity and queues the switch for the next turn', async () => {
    const switches: Array<{ key: string; model: string }> = [];
    engine.answer('switch_session_model', (args: unknown) => {
      switches.push(args as { key: string; model: string });
      return '“Brainstorm” switches to Gemini 4 Carbon (High) after its current turn.';
    });
    const s = fx.session({
      key: 'antigravity:antigravity:s1',
      title: 'Brainstorm',
      harness: 'antigravity',
      account: 'antigravity',
      status: 'working',
      live: true,
      hosted: true,
      model: 'gemini-4-neon-high',
    });
    const { host, unmount } = renderReply(s);
    await settle();
    await settle();
    await settle();

    const chip = host.querySelector<HTMLButtonElement>('.ca-modelmenu-chip');
    expect(chip).not.toBeNull();
    expect(chip?.title).toContain('from its next turn');

    act(() => chip!.click());
    await settle();

    const opts = Array.from(host.querySelectorAll<HTMLButtonElement>('.ca-modelmenu .ca-picker-opt'));
    expect(opts.length).toBe(2);
    expect(opts.every((b) => !b.disabled)).toBe(true);

    const carbon = opts.find((b) => b.textContent?.includes('Gemini 4 Carbon (High)'));
    expect(carbon).toBeDefined();
    act(() => carbon!.click());
    await settle();

    expect(switches).toEqual([{ key: s.key, model: 'gemini-4-carbon-high' }]);
    expect(host.querySelector('.ca-composer-note')?.textContent).toContain('after its current turn');
    unmount();
  });

  it('keeps model and effort enabled on a hosted session waiting on approval', async () => {
    const efforts: Array<{ key: string; effort: string }> = [];
    engine.answer('switch_session_effort', (args: unknown) => {
      efforts.push(args as { key: string; effort: string });
      return '“Fix” switches to medium effort after its current turn.';
    });
    const s = fx.session({
      key: 'claude:claude:s2',
      title: 'Fix',
      harness: 'claude',
      account: 'claude',
      status: 'needs',
      need: 'approval',
      live: true,
      hosted: true,
      model: 'opus',
      effort: 'high',
    });
    const { host, unmount } = renderReply(s);
    await settle();
    await settle();
    await settle();

    const chip = host.querySelector<HTMLButtonElement>('.ca-modelmenu-chip');
    expect(chip?.title).toContain('from its next turn');
    act(() => chip!.click());
    await settle();

    const opts = Array.from(host.querySelectorAll<HTMLButtonElement>('.ca-modelmenu .ca-picker-opt'));
    expect(opts.every((b) => !b.disabled)).toBe(true);

    const medium = Array.from(host.querySelectorAll<HTMLButtonElement>('.ca-modelmenu .ca-picker-foot [role=radio]')).find((b) => b.textContent?.trim() === 'medium');
    expect(medium).toBeDefined();
    act(() => medium!.click());
    await settle();

    expect(efforts).toEqual([{ key: s.key, effort: 'medium' }]);
    unmount();
  });

  it('keeps models pickable on an unloaded hosted session (live: false, way: null)', async () => {
    const switches: Array<{ key: string; model: string }> = [];
    engine.answer('switch_session_model', (args: unknown) => {
      switches.push(args as { key: string; model: string });
      return '“Experiments” is on Gemini 4 Carbon (High) now.';
    });
    const s = fx.session({
      key: 'antigravity:antigravity:s3',
      title: 'Experiments',
      harness: 'antigravity',
      account: 'antigravity',
      status: 'unread',
      live: false,
      hosted: true,
      model: 'gemini-4-neon-high',
    });
    const { host, unmount } = renderReply(s, null);
    await settle();
    await settle();
    await settle();

    const chip = host.querySelector<HTMLButtonElement>('.ca-modelmenu-chip');
    expect(chip).not.toBeNull();
    expect(chip?.title).toContain('for this session alone');

    act(() => chip!.click());
    await settle();

    const opts = Array.from(host.querySelectorAll<HTMLButtonElement>('.ca-modelmenu .ca-picker-opt'));
    expect(opts.length).toBe(2);
    expect(opts.every((b) => !b.disabled)).toBe(true);

    const carbon = opts.find((b) => b.textContent?.includes('Gemini 4 Carbon (High)'));
    expect(carbon).toBeDefined();
    act(() => carbon!.click());
    await settle();

    expect(switches).toEqual([{ key: s.key, model: 'gemini-4-carbon-high' }]);
    expect(host.querySelector('.ca-composer-note')?.textContent).toContain('Gemini 4 Carbon (High) now');
    unmount();
  });

  // A Codex session showed only Accept all once its agent had been let go of, 15 idle minutes on,
  // though its model could still be picked (2027-01-01).
  it('keeps modes pickable on an unloaded hosted session (live: false, way: null)', async () => {
    const switches: Array<{ key: string; mode: string }> = [];
    engine.answer('switch_session_mode', (args: unknown) => {
      const a = args as { key: string; mode: string };
      switches.push(a);
      return { message: '“Experiments” is in Read Only mode now.', mode: a.mode };
    });
    const s = fx.session({
      key: 'codex:codex:s-idle',
      title: 'Experiments',
      harness: 'codex',
      account: 'codex',
      status: 'idle',
      live: false,
      hosted: true,
      mode: { kind: 'other', label: 'Full access', detail: '', id: 'agent-full-access' },
      modes: [
        { kind: 'read-only', label: 'Read Only', detail: '', id: 'read-only' },
        { kind: 'other', label: 'Full access', detail: '', id: 'agent-full-access' },
      ],
    });
    const { host, unmount } = renderReply(s, null);
    await settle();
    await settle();

    expect(host.querySelector('.ca-acceptall')).toBeNull();
    const chip = host.querySelector<HTMLButtonElement>('.ca-modemenu:not(.ca-boxplace) .ca-modemenu-chip');
    expect(chip?.textContent?.trim()).toBe('Full access');
    act(() => chip!.click());
    await settle();
    expect(host.querySelector('.ca-modemenu .ca-mode-acceptall')).not.toBeNull();
    const readOnly = Array.from(host.querySelectorAll<HTMLButtonElement>('.ca-modemenu .ca-picker-opt')).find((b) => b.textContent?.includes('Read Only'));
    act(() => readOnly!.click());
    await settle();
    expect(switches).toEqual([{ key: s.key, mode: 'read-only' }]);
    expect(chip?.textContent?.trim()).toBe('Read Only');
    unmount();

    // One in a terminal has its mode pressed there, so only while it runs.
    const ended = renderReply(fx.session({ ...s, key: 'codex:codex:s-ended', hosted: false }), null);
    await settle();
    expect(ended.host.querySelector('.ca-modemenu:not(.ca-boxplace) .ca-modemenu-chip')).toBeNull();
    ended.unmount();
  });

  it('shows a hosted stop-timeout note instead of telling you to open the session elsewhere', async () => {
    engine.answer('session_cancel', () => 'Stopped.');
    const s = fx.session({
      key: 'claude:claude:s-stop',
      title: 'Long turn',
      harness: 'claude',
      account: 'claude',
      status: 'working',
      live: true,
      hosted: true,
    });
    const { host, unmount } = renderReply(s);
    await settle();
    await settle();

    vi.useFakeTimers();
    try {
      const stopBtn = host.querySelector<HTMLButtonElement>('.ca-composer-send.is-stop');
      expect(stopBtn).not.toBeNull();
      act(() => stopBtn!.click());
      await act(async () => {
        await vi.advanceTimersByTimeAsync(8000);
      });
      const note = host.querySelector('.ca-composer-note');
      expect(note?.textContent).toBe('Its agent hasn’t stopped yet. Give it a moment, or try Stop again.');
      expect(note?.classList.contains('is-error')).toBe(true);
    } finally {
      vi.useRealTimers();
      unmount();
    }
  });

  it('shows Accept all switch inside the mode dropdown on hosted sessions and toggles set_session_accept_all', async () => {
    const calls: Array<{ key: string; on: boolean }> = [];
    engine.answer('set_session_accept_all', (args: unknown) => {
      const a = args as { key: string; on: boolean };
      calls.push(a);
      return a.on ? 'Accept all is on.' : 'Accept all is off.';
    });
    const s = fx.session({
      key: 'antigravity:antigravity:s-accept',
      title: 'Review PR #1196',
      harness: 'antigravity',
      account: 'antigravity',
      status: 'working',
      live: true,
      hosted: true,
      mode: { kind: 'auto', label: 'Auto', detail: '', id: 'auto' },
      modes: [
        { kind: 'skips', label: 'Always proceed', detail: '', id: 'default' },
        { kind: 'auto', label: 'Auto', detail: '', id: 'auto' },
      ],
    });
    const { host, unmount } = renderReply(s);
    await settle();
    await settle();

    // No separate Accept all chip beside the mode menu.
    expect(host.querySelector('.ca-acceptall')).toBeNull();
    const modeChip = host.querySelector<HTMLButtonElement>('.ca-modemenu:not(.ca-boxplace) .ca-modemenu-chip');
    expect(modeChip).not.toBeNull();
    expect(modeChip?.textContent?.trim()).toBe('Auto');
    expect(modeChip?.classList.contains('is-acceptall')).toBe(false);

    act(() => modeChip!.click());
    await settle();

    const toggle = host.querySelector<HTMLButtonElement>('.ca-modemenu .ca-picker-foot .ca-mode-acceptall');
    expect(toggle).not.toBeNull();
    expect(toggle?.getAttribute('role')).toBe('switch');
    expect(toggle?.getAttribute('aria-checked')).toBe('false');
    expect(toggle?.textContent).toContain('Dangerously accept all');
    expect(toggle?.textContent).toContain('Codealong automatically allows tool calls for this session. Plans, questions, and links still ask.');

    act(() => toggle!.click());
    await settle();
    expect(calls).toEqual([{ key: s.key, on: true }]);
    expect(toggle?.getAttribute('aria-checked')).toBe('true');
    expect(toggle?.classList.contains('is-on')).toBe(true);
    expect(modeChip?.classList.contains('is-acceptall')).toBe(true);
    expect(modeChip?.textContent?.trim()).toBe('Auto · Accepting all');

    act(() => toggle!.click());
    await settle();
    expect(calls).toEqual([
      { key: s.key, on: true },
      { key: s.key, on: false },
    ]);
    expect(toggle?.getAttribute('aria-checked')).toBe('false');
    expect(modeChip?.classList.contains('is-acceptall')).toBe(false);
    expect(modeChip?.textContent?.trim()).toBe('Auto');
    unmount();

    // Falls back to the standalone footer toggle when a hosted session has no mode menu (e.g. archived).
    const modeless = renderReply(fx.session({ ...s, key: 'antigravity:antigravity:s-modeless', live: false, mode: undefined, modes: [] }), null);
    await settle();
    expect(modeless.host.querySelector('.ca-acceptall')).not.toBeNull();
    modeless.unmount();

    // Omitted from the mode dropdown (and footer) for non-hosted sessions and asks-first bots.
    const terminal = renderReply(fx.session({ ...s, key: 'antigravity:antigravity:s-term', hosted: false }), { kind: 'type', pid: 1 });
    await settle();
    expect(terminal.host.querySelector('.ca-acceptall')).toBeNull();
    const termChip = terminal.host.querySelector<HTMLButtonElement>('.ca-modemenu:not(.ca-boxplace) .ca-modemenu-chip');
    expect(termChip).not.toBeNull();
    act(() => termChip!.click());
    await settle();
    expect(terminal.host.querySelector('.ca-mode-acceptall')).toBeNull();
    terminal.unmount();

    const asksBot = renderReply(
      fx.session({
        ...s,
        key: 'antigravity:antigravity:s-bot',
        bot: { id: 'b1', slug: 'bot', name: 'Bot', n: 1, current: true, paused: false, asksFirst: true },
      }),
    );
    await settle();
    expect(asksBot.host.querySelector('.ca-acceptall')).toBeNull();
    const botChip = asksBot.host.querySelector<HTMLButtonElement>('.ca-modemenu:not(.ca-boxplace) .ca-modemenu-chip');
    expect(botChip).not.toBeNull();
    act(() => botChip!.click());
    await settle();
    expect(asksBot.host.querySelector('.ca-mode-acceptall')).toBeNull();
    asksBot.unmount();
  });

  it('reaches and turns off Accept all inside the mode dropdown using keyboard events', async () => {
    const calls: Array<{ key: string; on: boolean }> = [];
    engine.answer('set_session_accept_all', (args: unknown) => {
      const a = args as { key: string; on: boolean };
      calls.push(a);
      return a.on ? 'Accept all is on.' : 'Accept all is off.';
    });
    const s = fx.session({
      key: 'antigravity:antigravity:s-accept-kbd',
      title: 'Keyboard toggle',
      harness: 'antigravity',
      account: 'antigravity',
      status: 'working',
      live: true,
      hosted: true,
      acceptAll: true,
      mode: { kind: 'auto', label: 'Auto', detail: '', id: 'auto' },
      modes: [
        { kind: 'skips', label: 'Always proceed', detail: '', id: 'default' },
        { kind: 'auto', label: 'Auto', detail: '', id: 'auto' },
      ],
    });
    const { host, unmount } = renderReply(s);
    await settle();
    await settle();

    const modeChip = host.querySelector<HTMLButtonElement>('.ca-modemenu:not(.ca-boxplace) .ca-modemenu-chip')!;
    expect(modeChip.tabIndex).toBe(0);
    expect(modeChip.classList.contains('is-acceptall')).toBe(true);
    expect(modeChip.textContent?.trim()).toBe('Auto · Accepting all');

    act(() => modeChip.click());
    await settle();

    const filter = host.querySelector<HTMLInputElement>('.ca-modemenu .ca-picker-filter')!;
    const toggle = host.querySelector<HTMLButtonElement>('.ca-modemenu .ca-picker-foot .ca-mode-acceptall')!;
    filter.focus();
    expect(document.activeElement).toBe(filter);

    const press = (key: string, init: KeyboardEventInit = {}) => {
      act(() => {
        document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init }));
      });
    };

    // Tab moves from the filter into the Accept all switch, and Space turns it off.
    press('Tab');
    expect(document.activeElement).toBe(toggle);
    expect(toggle.getAttribute('aria-checked')).toBe('true');

    press(' ');
    await settle();
    expect(calls).toEqual([{ key: s.key, on: false }]);
    expect(toggle.getAttribute('aria-checked')).toBe('false');
    expect(modeChip.classList.contains('is-acceptall')).toBe(false);
    expect(modeChip.textContent?.trim()).toBe('Auto');
    // Focus stays on the switch after toggling so keyboard users aren't dropped to document.body.
    expect(document.activeElement).toBe(toggle);

    // Enter toggles it back on, and Shift+Tab moves back to the filter.
    press('Enter');
    await settle();
    expect(calls).toEqual([
      { key: s.key, on: false },
      { key: s.key, on: true },
    ]);
    expect(toggle.getAttribute('aria-checked')).toBe('true');

    press('Tab', { shiftKey: true });
    expect(document.activeElement).toBe(filter);

    // Escape from the switch closes the menu and returns focus to the composer.
    press('Tab');
    expect(document.activeElement).toBe(toggle);
    press('Escape');
    await settle();
    expect(host.querySelector('.ca-modemenu .ca-picker')).toBeNull();
    expect(document.activeElement).toBe(host.querySelector('textarea'));

    // Tabbing past the switch closes the menu.
    act(() => modeChip.click());
    await settle();
    host.querySelector<HTMLInputElement>('.ca-modemenu .ca-picker-filter')!.focus();
    press('Tab');
    expect(document.activeElement).toBe(host.querySelector('.ca-mode-acceptall'));
    press('Tab');
    await settle();
    expect(host.querySelector('.ca-modemenu .ca-picker')).toBeNull();
    unmount();
  });
});
