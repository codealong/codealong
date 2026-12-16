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

/** An archived session that last worked `daysAgo`, marked done then where `kept` says what's kept
 *  of it (`Session.done`), else only archived. */
const archived = (key: string, daysAgo: number, kept?: Partial<NonNullable<Session['done']>>): SessionItem => {
  const lane = fx.lane({ id: '/r/northwind' });
  const at = fx.NOW - daysAgo * DAY;
  const done = kept && { at, until: at + 3 * DAY, ...kept };
  return { kind: 'agent', key: `${lane.id}::${key}`, lane, session: fx.session({ key, title: key, status: 'stopped', archived: true, statusSince: at, lastActivity: at, done }) };
};

/** The Done & Archived section as text, top to bottom: each row's title after `✓` for a check
 *  (Done) or `□` for the archive box, with its Done chip's words in brackets, and its button. */
function archivedText(el: HTMLElement): string[] {
  const section = el.querySelector('.ca-archived');
  if (!section) return [];
  const chip = (lane: HTMLElement) => {
    const words = lane.querySelector('.ca-donechip')?.textContent;
    return words ? ` (${words})` : '';
  };
  const rows = [...section.querySelectorAll<HTMLElement>('.ca-lane')].map((lane) => `${lane.querySelector('.ca-glyph--done') ? '✓' : lane.querySelector('.ca-glyph--archived') ? '□' : '?'} ${lane.querySelector('.ca-agentline-title')?.textContent ?? ''}${chip(lane)}`);
  const more = [...section.querySelectorAll<HTMLElement>('.ca-archived-more')].map((b) => `[${b.textContent}]`);
  return [...rows, ...more];
}

function render(props: { archived: SessionItem[]; count?: number; doneOnly?: boolean; doneLoaded?: boolean; open: boolean; hasMore?: boolean; error?: string; toggle?: () => void }) {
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
        archivedDoneOnly={props.doneOnly}
        archivedDoneLoaded={props.doneLoaded}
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

describe('Done & Archived', () => {
  const rows = [
    // Marked done a couple of hours ago: Done, its worktree kept three days.
    archived('Retry the export', 0.1, {}),
    // Marked done five days ago, its worktree kept past its days while its pull request is open.
    archived('Rename the setting', 5, { waits: true, held: 'its pull request is open' }),
    // Only archived: Archived at once, with nothing kept.
    archived('Upgrade the picker', 0.2),
    // Marked done a month ago, its worktree long gone: Archived.
    archived('Old billing page', 30, {}),
  ];

  it('lists what’s Done first, with a check for its box and how long it’s kept, then what’s Archived', () => {
    // As the engine pages them, by last activity: one Archived since lists after both Done.
    const { el, unmount } = render({ archived: [rows[0], rows[2], rows[1], rows[3]], open: true });
    expect(archivedText(el)).toEqual(['✓ Retry the export (3d)', '✓ Rename the setting (Kept)', '□ Upgrade the picker', '□ Old billing page']);
    expect(el.querySelector('.ca-glyph--done')?.getAttribute('aria-label')).toBe('Done');
    expect(el.querySelector('.ca-archived [role="heading"]')?.textContent).toContain('Done & Archived');
    expect(el.querySelectorAll('.ca-donechip')[1]?.getAttribute('title')).toContain('its pull request is open');
    unmount();
  });

  it('lists only the Done ones a search found with the section shut, and offers the rest', () => {
    const toggle = vi.fn();
    // Six found: two Done, and of the four Archived one has loaded.
    const { el, folded, unmount } = render({ archived: rows.slice(0, 3), count: 6, doneOnly: true, doneLoaded: true, open: true, toggle });
    expect(folded()).toBe(false);
    expect(archivedText(el)).toEqual(['✓ Retry the export (3d)', '✓ Rename the setting (Kept)', '[Show 4 earlier]']);
    act(() => el.querySelector<HTMLButtonElement>('.ca-archived-more')?.click());
    expect(toggle).toHaveBeenCalledTimes(1);
    unmount();
  });

  it('loads more before counting what’s earlier while the engine has more Done ones to give', () => {
    // An Archived one listed beside the pages (a linked machine's) doesn't say the Done are all in.
    const { el, unmount } = render({ archived: rows.slice(0, 3), count: 61, doneOnly: true, doneLoaded: false, open: true, hasMore: true });
    expect(archivedText(el)).toEqual(['✓ Retry the export (3d)', '✓ Rename the setting (Kept)', '[Show more]']);
    unmount();
  });

  it('shows why a search of the archive failed, with Retry, though nothing Done loaded', () => {
    const { el, folded, unmount } = render({ archived: [], count: 0, doneOnly: true, open: true, error: 'The engine didn’t answer.' });
    expect(folded()).toBe(false);
    expect(el.querySelector('.ca-archived-error')?.textContent).toContain('The engine didn’t answer.');
    expect(archivedText(el)).toEqual(['[Retry]']);
    unmount();
  });

  it('loads more before counting what’s earlier while every row loaded is Done', () => {
    const { el, unmount } = render({ archived: rows.slice(0, 2), count: 60, doneOnly: true, open: true, hasMore: true });
    expect(archivedText(el)).toEqual(['✓ Retry the export (3d)', '✓ Rename the setting (Kept)', '[Show more]']);
    unmount();
  });

  it('stays shut when a search finds nothing Done, its count still saying what it found', () => {
    const { el, folded, unmount } = render({ archived: rows.slice(2), count: 2, doneOnly: true, open: true });
    expect(folded()).toBe(true);
    expect(archivedText(el)).toEqual([]);
    expect(el.querySelector('.ca-archived .ca-bay-count')?.textContent).toBe('2');
    unmount();
  });
});
