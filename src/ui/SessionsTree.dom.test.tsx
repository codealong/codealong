// @vitest-environment jsdom
import { createRoot } from 'react-dom/client';
import { describe, expect, it } from 'vitest';
import { act } from '../testing/dom';
import * as fx from '../testing/fixtures';
import type { HelperCount } from '../boardLists';
import type { Session } from '../types';
import { sessionSections, SessionsView, type SessionItem } from './SessionsView';

const NONE: ReadonlySet<string> = new Set();
const noop = () => {};

const row = (key: string, over: Partial<Session> = {}): SessionItem => {
  const lane = fx.lane({ id: '/r/northwind' });
  return { kind: 'agent', key: `${lane.id}::${key}`, lane, session: fx.session({ key, title: key, status: 'working', statusSince: fx.NOW - 60_000, lastActivity: fx.NOW, ...over }) };
};

/** Each row of the list as text: its title (a fold's words), how far in it's set, and the thread
 *  it draws: the levels going on past it, where it turns in from, and `v` when it opens. */
function drawn(el: HTMLElement): string[] {
  return [...el.querySelectorAll<HTMLElement>('.ca-lane')].map((lane) => {
    const title = lane.querySelector('.ca-agentline-title, .ca-foldrow-btn')?.textContent ?? '';
    const depth = lane.style.getPropertyValue('--tree-depth') || '0';
    const lines = [...lane.querySelectorAll<HTMLElement>('.ca-treeline')].map((t) => {
      const level = t.style.getPropertyValue('--tree-level');
      return t.classList.contains('is-turn') ? `└${level}` : t.classList.contains('is-down') ? `v${level}` : `│${level}`;
    });
    return `${depth} ${title} ${lines.join(' ')}`.trim();
  });
}

describe('a family in Sessions', () => {
  it('nests each row as deep as it is, the thread from each session to the last row under it, and a fold after its own', () => {
    const boss = row('boss', { status: 'idle', statusSince: null });
    const kid = row('kid', { helper: { parent: 'boss' }, statusSince: fx.NOW - 3_600_000 });
    const grandkid = row('grandkid', { helper: { parent: 'kid' } });
    const other = row('other', { helper: { parent: 'boss' } });
    const sections = sessionSections([boss, kid, grandkid, other], 'status', fx.NOW);
    // Every helper of the kid listed (its chip's double-click), one of them finished, so the way
    // back follows them: it's offered only while folding would take one away (lanes.ts `foldsOf`).
    const glance = { key: 'grandkid', title: 'grandkid', status: 'working' as const, since: fx.NOW - 60_000, review: null, excerpt: null, account: 'claude', model: null, worktree: null, reports: false };
    const done = { ...glance, key: 'done', title: 'done', status: 'idle' as const };
    const kidHelpers: HelperCount = { count: 2, working: 1, waiting: 0, each: [glance, done] };
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    act(() =>
      root.render(
        <SessionsView
          listening={[]}
          pinned={[]}
          sections={sections}
          sort="status"
          lines="two"
          now={fx.NOW}
          selectedKey={null}
          picked={NONE}
          domId={(r) => r.key}
          onSelect={noop}
          onOpen={noop}
          onContextMenu={noop}
          onPrMenu={noop}
          onPrShow={noop}
          onPrOpen={noop}
          onPlacePinned={noop}
          onUnpin={noop}
          pinnedKeys={NONE}
          desktop={() => null}
          archived={[]}
          helpersOf={(k) => (k === 'kid' ? kidHelpers : undefined)}
          helpersShown={new Set(['kid'])}
        />,
      ),
    );
    expect(drawn(el)).toEqual([
      // boss
      // ├ kid
      // │ ├ grandkid
      // │ └ (the way back from kid's helpers)
      // └ other
      '0 boss v0',
      '1 kid │0 └0 v1',
      '2 grandkid │0 │1 └1',
      `2 ${el.querySelector('.ca-foldrow-btn')?.textContent} │0 └1`,
      '1 other └0',
    ]);
    act(() => root.unmount());
    el.remove();
  });
});
