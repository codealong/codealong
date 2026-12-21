// @vitest-environment jsdom
import { mountHook } from '../testing/dom';
import { StrictMode, act, createElement, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { describe, expect, it } from 'vitest';
import * as fx from '../testing/fixtures';
import type { Session } from '../types';
import { useSessionSections, type SessionItem } from './SessionsView';

const H = 3_600_000;
const row = (key: string, over: Partial<Session>): SessionItem => ({ kind: 'agent', key: `lane::${key}`, lane: fx.lane(), session: fx.session({ key, lastActivity: H, lastPromptAt: H, ...over }) });
const working = (key: string, since: number, over: Partial<Session> = {}) => row(key, { status: 'working', statusSince: since, ...over });
const order = (sections: ReturnType<typeof useSessionSections>) => sections.flatMap((s) => [s.id, ...s.rows.map((r) => r.session.key)]);

// The list holds each row under Working in its place from one board to the next while it stays
// there (SessionsView.tsx `WorkingHeld`), however many times React runs it.
describe('useSessionSections', () => {
  it('holds a row under Working in place as the time its status began moves, and lists one that comes back at the end', () => {
    const view = mountHook((rows: SessionItem[]) => useSessionSections(rows, 'status', 10 * H, 'apart'), [working('a', 1 * H), working('b', 2 * H), working('c', 3 * H)]);
    expect(order(view.current)).toEqual(['working', 'a', 'b', 'c']);
    // a's helpers' wait moves on, and it's still under Working.
    view.rerender([working('a', 1 * H, { status: 'idle', waitingHelpers: { working: 1, waiting: 0, since: 4 * H } }), working('b', 2 * H), working('c', 3 * H)]);
    expect(order(view.current)).toEqual(['working', 'a', 'b', 'c']);
    view.rerender([working('a', 5 * H), working('b', 2 * H), working('c', 3 * H)]);
    expect(order(view.current)).toEqual(['working', 'a', 'b', 'c']);
    // a's turn ends: Your turn. Back at work, it joins Working's end.
    view.rerender([row('a', { status: 'unread', statusSince: 6 * H }), working('b', 2 * H), working('c', 3 * H)]);
    expect(order(view.current)).toEqual(['unread', 'a', 'working', 'b', 'c']);
    view.rerender([working('a', 7 * H), working('b', 2 * H), working('c', 3 * H)]);
    expect(order(view.current)).toEqual(['working', 'b', 'c', 'a']);
  });

  it('holds places the same under StrictMode, which runs it twice', () => {
    let out: string[] = [];
    function Host({ rows }: { rows: SessionItem[] }): ReactNode {
      out = order(useSessionSections(rows, 'status', 10 * H, 'apart'));
      return null;
    }
    const root = createRoot(document.body.appendChild(document.createElement('div')));
    const render = (rows: SessionItem[]) => act(() => root.render(createElement(StrictMode, null, createElement(Host, { rows }))));
    render([working('a', 1 * H), working('b', 2 * H)]);
    expect(out).toEqual(['working', 'a', 'b']);
    render([working('a', 3 * H), working('b', 2 * H)]);
    expect(out).toEqual(['working', 'a', 'b']);
    act(() => root.unmount());
  });
});
