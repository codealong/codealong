// @vitest-environment jsdom
import { createRoot } from 'react-dom/client';
import { describe, expect, it, vi } from 'vitest';
import { act } from '../testing/dom';
import * as fx from '../testing/fixtures';
import type { Session } from '../types';
import { SessionsView, type SessionItem } from './SessionsView';

const NONE: ReadonlySet<string> = new Set();
const noop = () => {};
const DAY = 86_400_000;

const done = (key: string, daysAgo: number, over: Partial<Session> = {}): SessionItem => {
  const lane = fx.lane({ id: '/r/northwind' });
  const at = fx.NOW - daysAgo * DAY;
  return { kind: 'agent', key: `${lane.id}::${key}`, lane, session: fx.session({ key, title: key, status: 'stopped', archived: true, statusSince: at, lastActivity: at, ...over }) };
};

/** The Archived section as text, top to bottom: each row's title after `✓` for a check (done this
 *  week) or `□` for the archive box, and its button. */
function archivedText(el: HTMLElement): string[] {
  const section = el.querySelector('.ca-archived');
  if (!section) return [];
  const rows = [...section.querySelectorAll<HTMLElement>('.ca-lane')].map((lane) => `${lane.querySelector('.ca-glyph--done') ? '✓' : lane.querySelector('.ca-glyph--archived') ? '□' : '?'} ${lane.querySelector('.ca-agentline-title')?.textContent ?? ''}`);
  const more = [...section.querySelectorAll<HTMLElement>('.ca-archived-more')].map((b) => `[${b.textContent}]`);
  return [...rows, ...more];
}

function render(props: { archived: SessionItem[]; count?: number; recentOnly?: boolean; recentLoaded?: boolean; open: boolean; hasMore?: boolean; error?: string; toggle?: () => void }) {
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() =>
    root.render(
      <SessionsView
        listening={[]}
        pinned={[]}
        sections={[]}
        sort="status"
        lines="one"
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
        archived={props.archived}
        archivedRecentOnly={props.recentOnly}
        archivedRecentLoaded={props.recentLoaded}
        archivedCount={props.count}
        archivedHasMore={props.hasMore}
        archivedError={props.error}
        onLoadMoreArchived={noop}
        onRetryArchived={noop}
        sectionFolded={(id) => id === 'archived' && !props.open}
        sectionToggle={(id) => (id === 'archived' ? props.toggle : undefined)}
      />,
    ),
  );
  return { el, folded: () => el.querySelector('.ca-archived .ca-bay')?.classList.contains('is-folded') ?? null, unmount: () => act(() => root.unmount()) };
}

describe('Recently done, in Archived', () => {
  const rows = [done('Retry the export', 0.1), done('Rename the setting', 5), done('Upgrade the picker', 9), done('Old billing page', 30)];

  it('has a check for the box of what was done this week, with Archived open, and no headings', () => {
    const { el, unmount } = render({ archived: rows, open: true });
    expect(archivedText(el)).toEqual(['✓ Retry the export', '✓ Rename the setting', '□ Upgrade the picker', '□ Old billing page']);
    expect(el.querySelector('.ca-glyph--done')?.getAttribute('aria-label')).toBe('Recently done');
    unmount();
  });

  it('lists only what a search found done this week with Archived shut, and offers the rest', () => {
    const toggle = vi.fn();
    // Six found: two this week, and of the four before it one has loaded.
    const { el, folded, unmount } = render({ archived: rows.slice(0, 3), count: 6, recentOnly: true, recentLoaded: true, open: true, toggle });
    expect(folded()).toBe(false);
    expect(archivedText(el)).toEqual(['✓ Retry the export', '✓ Rename the setting', '[Show 4 earlier]']);
    act(() => el.querySelector<HTMLButtonElement>('.ca-archived-more')?.click());
    expect(toggle).toHaveBeenCalledTimes(1);
    unmount();
  });

  it('loads more before counting what’s earlier while the engine has more of this week’s to give', () => {
    // An older one listed beside the pages (a linked machine's) doesn't say the week's are all in.
    const { el, unmount } = render({ archived: rows.slice(0, 3), count: 61, recentOnly: true, recentLoaded: false, open: true, hasMore: true });
    expect(archivedText(el)).toEqual(['✓ Retry the export', '✓ Rename the setting', '[Show more]']);
    unmount();
  });

  it('shows why a search of the archive failed, with Retry, though nothing from this week loaded', () => {
    const { el, folded, unmount } = render({ archived: [], count: 0, recentOnly: true, open: true, error: 'The engine didn’t answer.' });
    expect(folded()).toBe(false);
    expect(el.querySelector('.ca-archived-error')?.textContent).toContain('The engine didn’t answer.');
    expect(archivedText(el)).toEqual(['[Retry]']);
    unmount();
  });

  it('loads more before counting what’s earlier while every row loaded is this week’s', () => {
    const { el, unmount } = render({ archived: rows.slice(0, 2), count: 60, recentOnly: true, open: true, hasMore: true });
    expect(archivedText(el)).toEqual(['✓ Retry the export', '✓ Rename the setting', '[Show more]']);
    unmount();
  });

  it('stays shut when a search finds nothing done this week, its count still saying what it found', () => {
    const { el, folded, unmount } = render({ archived: rows.slice(2), count: 2, recentOnly: true, open: true });
    expect(folded()).toBe(true);
    expect(archivedText(el)).toEqual([]);
    expect(el.querySelector('.ca-archived .ca-bay-count')?.textContent).toBe('2');
    unmount();
  });
});
