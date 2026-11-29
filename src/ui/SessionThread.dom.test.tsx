// @vitest-environment jsdom
import { beforeAll, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { session } from '../testing/fixtures';
import type { TranscriptItem, TranscriptPage } from '../types';
import { SessionThread } from './SessionThread';

beforeAll(() => {
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
});

const item = (cursor: number, kind: TranscriptItem['kind'], text: string, extra: Partial<TranscriptItem> = {}): TranscriptItem => ({
  at: 1_700_000_000_000 + cursor * 1000,
  kind,
  text,
  failed: false,
  cursor,
  n: 0,
  ...extra,
});

describe('SessionThread orchestrator loading and pinned prompt', () => {
  it('loads all quiet pages automatically and never pins a folded schedule start over the note', async () => {
    const schedulePrompt = 'You’re Codealong’s orchestrator.\n\nThis comes from the schedule “Codealong orchestrator”: run for “iOS parity”.';
    const pages: Record<string, TranscriptPage> = {
      null: {
        items: [item(300, 'codealong', 'Run 3'), item(310, 'agent', '—')],
        before: 200,
        after: 320,
      },
      '200': {
        items: [item(200, 'codealong', 'Run 2'), item(210, 'agent', '—')],
        before: 100,
        after: 320,
      },
      '100': {
        items: [item(0, 'you', schedulePrompt), item(10, 'agent', '—')],
        before: null,
        after: 320,
      },
    };
    const requested: (number | null)[] = [];
    engine.answer('session_page', (args: Record<string, unknown>) => {
      const before = (args.before as number | null | undefined) ?? null;
      requested.push(before);
      return pages[String(before)];
    });
    engine.answer('session_newer', () => ({ items: [], before: null, after: 320 }));
    engine.answer('session_stream', () => null);

    const orch = session({
      key: 'antigravity:antigravity:orch-quiet',
      status: 'idle',
      orchestrator: { schedule: 's-orch', project: 'Codealong' },
    });
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => {
      root.render(createElement(SessionThread, { session: orch, now: 1_700_000_500_000, onOpen: () => {}, fallback: null }));
    });
    // Let page 1 -> auto loadOlder page 2 -> auto loadOlder page 3 settle.
    for (let i = 0; i < 6; i++) await settle();

    // Every earlier page was loaded automatically (not blocked by loading.current still true in .finally).
    expect(requested).toContain(null);
    expect(requested).toContain(200);
    expect(requested).toContain(100);
    // All 3 quiet runs folded into a single note, with no "Loading earlier…" left behind.
    expect(host.querySelector('.ca-thread-start')).toBeNull();
    expect(host.querySelector('.ca-thread-note')?.textContent).toBe('Looked 3 times: nothing new');
    // The folded schedule start prompt must NOT be pinned over the note.
    expect(host.querySelector('.ca-thread-pinned')).toBeNull();

    act(() => root.unmount());
  });

  it('skips an orchestrator’s opening schedule prompt during lookBack, while still pinning a real user prompt', async () => {
    const schedulePrompt = 'You’re Codealong’s orchestrator.\n\nThis comes from the schedule “Codealong orchestrator”: run for “iOS parity”.';
    const userPrompt = 'Can you check the release branch too?';
    const mountWithPages = async (key: string, pageMap: Record<string, TranscriptPage>) => {
      engine.answer('session_page', (args: Record<string, unknown>) => pageMap[String((args.before as number | null | undefined) ?? null)]);
      engine.answer('session_newer', () => ({ items: [], before: null, after: 400 }));
      engine.answer('session_stream', () => null);
      const orch = session({ key, status: 'idle', orchestrator: { schedule: 's-orch', project: 'Codealong' } });
      const host = document.body.appendChild(document.createElement('div'));
      const root = createRoot(host);
      act(() => {
        root.render(createElement(SessionThread, { session: orch, now: 1_700_000_500_000, onOpen: () => {}, fallback: null }));
      });
      // Make the scroller taller than the viewport so place() does not auto-load page 2.
      const scroller = host.querySelector<HTMLElement>('.ca-thread')!;
      Object.defineProperty(scroller, 'clientHeight', { value: 400, configurable: true });
      Object.defineProperty(scroller, 'scrollHeight', { value: 2000, configurable: true });
      for (let i = 0; i < 6; i++) await settle();
      const pinned = host.querySelector('.ca-thread-pintext')?.textContent ?? null;
      act(() => root.unmount());
      host.remove();
      return pinned;
    };

    const pinnedSchedule = await mountWithPages('antigravity:antigravity:orch-sched', {
      null: { items: [item(200, 'codealong', 'Run 2'), item(210, 'agent', 'Something new to report.')], before: 100, after: 400 },
      '100': { items: [item(0, 'you', schedulePrompt), item(10, 'agent', '—')], before: null, after: 400 },
    });
    expect(pinnedSchedule).toBeNull();

    const pinnedUser = await mountWithPages('antigravity:antigravity:orch-user', {
      null: { items: [item(200, 'codealong', 'Run 2'), item(210, 'agent', 'Something new to report.')], before: 100, after: 400 },
      '100': { items: [item(0, 'you', schedulePrompt), item(10, 'agent', '—'), item(50, 'you', userPrompt), item(60, 'agent', 'Checked.')], before: null, after: 400 },
    });
    expect(pinnedUser).toBe(userPrompt);
  });
});
