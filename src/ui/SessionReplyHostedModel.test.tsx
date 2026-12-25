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

  it('shows Accept all toggle beside mode on hosted sessions and toggles set_session_accept_all', async () => {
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

    const toggle = host.querySelector<HTMLButtonElement>('.ca-acceptall');
    expect(toggle).not.toBeNull();
    expect(toggle?.getAttribute('aria-pressed')).toBe('false');
    expect(toggle?.textContent?.trim()).toBe('Accept all');

    act(() => toggle!.click());
    await settle();
    expect(calls).toEqual([{ key: s.key, on: true }]);
    expect(toggle?.getAttribute('aria-pressed')).toBe('true');
    expect(toggle?.classList.contains('is-on')).toBe(true);
    expect(toggle?.textContent?.trim()).toBe('Accepting all');

    act(() => toggle!.click());
    await settle();
    expect(calls).toEqual([
      { key: s.key, on: true },
      { key: s.key, on: false },
    ]);
    expect(toggle?.getAttribute('aria-pressed')).toBe('false');
    unmount();

    // Omitted for non-hosted sessions and asks-first bots.
    const terminal = renderReply(fx.session({ ...s, key: 'antigravity:antigravity:s-term', hosted: false }), { kind: 'type', pid: 1 });
    await settle();
    expect(terminal.host.querySelector('.ca-acceptall')).toBeNull();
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
    asksBot.unmount();
  });
});
