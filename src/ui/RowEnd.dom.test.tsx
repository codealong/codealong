// @vitest-environment jsdom
import '../testing/dom';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ALL_PROJECTS } from '../quick';
import * as fx from '../testing/fixtures';
import type { Lane, PrItem, Session } from '../types';
import { ProjectIcons, projectIconMap, ProjectShown } from './ProjectSaid';
import { BoardPrs } from './primitives';
import { RowEnd } from './RowEnd';
import { prFactWords, useRowPrs, type PrActs } from './SessionPrs';

globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

const NOW = 1_800_000_000_000;
let cleanup = () => {};
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const pr = (number: number, over: Partial<PrItem> = {}) =>
  ({ key: `northwind/app#${number}`, repo: 'app', number, title: `Change ${number}`, url: `https://github.com/northwind/app/pull/${number}`, state: 'open', checks: { passed: 2, failed: 0, pending: 0 }, merge: 'clean', updatedAt: NOW - number, mergedAt: null, closedAt: null, sessions: [{ key: 's1' }], ...over }) as unknown as PrItem;

function mount({ session = {}, lane = {}, prs = [], all = prs, acts = {}, shown = ALL_PROJECTS, icon }: { session?: Partial<Session>; lane?: Partial<Lane>; prs?: PrItem[]; all?: PrItem[]; acts?: PrActs; shown?: string; icon?: string } = {}) {
  const s = fx.session({ key: 's1', ...session });
  const l = fx.lane({ project: 'Northwind', repo: 'northwind-app', origin: 'main', ...lane });
  function End() {
    return <RowEnd s={s} lane={l} now={NOW} prs={useRowPrs(prs)} prActs={acts} place="said">{null}</RowEnd>;
  }
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  act(() => root.render(<ProjectShown.Provider value={shown}><ProjectIcons.Provider value={projectIconMap([{ name: l.project, icon }])}><BoardPrs.Provider value={new Map(all.map((p) => [p.url.toLowerCase(), p]))}><End /></BoardPrs.Provider></ProjectIcons.Provider></ProjectShown.Provider>));
  cleanup = () => {
    act(() => root.unmount());
    host.remove();
  };
  return host;
}

describe('the end of a one-line row', () => {
  it('has a place for the repo and one for its PRs, empty or not, so they line up', () => {
    const end = mount().querySelector('.ca-rowend')!;
    expect([...end.children].map((c) => c.className)).toEqual(['ca-rowend-words', 'ca-rowend-place', 'ca-rowend-pr']);
    expect(end.textContent).toBe('');
  });

  it('is the same under one project, less the column every row would repeat', () => {
    const ends = [ALL_PROJECTS, 'Northwind'].map((shown) => {
      const html = [...mount({ shown, session: { insight: { landing: 'committed' } as Session['insight'], status: 'unread' }, prs: [pr(1)] }).querySelector('.ca-rowend')!.children];
      const parts = html.map((c) => c.className);
      cleanup();
      cleanup = () => {};
      return parts;
    });
    expect(ends).toEqual([['ca-rowend-words', 'ca-rowend-place', 'ca-rowend-pr'], ['ca-rowend-words', 'ca-rowend-pr']]);
  });

  it('draws the project’s picture, or a folder when it has none', () => {
    expect(mount().querySelector('.ca-rowend-place img')).toBeNull();
    expect(document.querySelector('.ca-rowend-place svg')).not.toBeNull();
    cleanup();
    expect(mount({ icon: 'data:image/png;base64,AA==' }).querySelector('.ca-rowend-place img')).not.toBeNull();
  });

  it('names the project and repo when the pointer rests on its picture', () => {
    vi.useFakeTimers();
    const place = mount({ lane: { branch: 'main', device: { name: 'Studio Mac', short: 'Studio', color: 'teal', online: true, lastSeen: null } } }).querySelector<HTMLElement>('.ca-rowend-place')!;
    expect(place.getAttribute('aria-label')).toBe('Northwind / northwind-app');
    place.getClientRects = () => [new DOMRect(40, 40, 14, 20)] as unknown as DOMRectList;
    act(() => {
      place.dispatchEvent(new MouseEvent('mouseover', { bubbles: true }));
      vi.advanceTimersByTime(500);
    });
    expect(document.querySelector('.ca-placecard strong')?.textContent).toBe('Northwind / northwind-app');
    expect(document.querySelector('.ca-placecard')?.textContent).toContain('On Studio Mac');
  });

  it('leaves what holds a PR up to its agent and its card, and says one is approved', () => {
    const failing = pr(2, { checks: { passed: 1, failed: 1, pending: 0 } as PrItem['checks'] });
    const alone = mount({ prs: [failing] });
    expect(alone.querySelector('.ca-rowend-pr .ca-prglyph')?.className).toContain('is-plain');
    expect(alone.querySelector('.ca-rowend')?.textContent).toBe('');
    cleanup();
    const host = mount({ prs: [pr(1), failing, pr(3, { state: 'approved' })] });
    expect(host.querySelector('.ca-rowend-pr .ca-prglyph')?.className).toContain('is-pass');
    expect(host.querySelector('.ca-rowend-count')?.textContent).toBe('3');
  });

  it('shows no icon for a merged PR alone', () => {
    expect(mount({ prs: [pr(1, { state: 'merged' })] }).querySelector('.ca-prglyph')).toBeNull();
  });

  it('says a PR’s review and checks after where it stands', () => {
    expect(prFactWords(pr(1, { reviewersAsked: ['ana', 'ken'], reviewRequested: true }))).toEqual(['waits on you, ana and ken', '2 checks passed']);
    expect(prFactWords(pr(2, { state: 'approved', checks: { passed: 1, failed: 1, pending: 0 } as PrItem['checks'] }))).toEqual(['approved']);
  });

  it('lists every PR in its card, the merged ones folded, and a click shows one', () => {
    vi.useFakeTimers();
    const onShow = vi.fn();
    const open = [pr(1), pr(2, { merge: 'conflicts' })];
    const host = mount({ prs: open, all: [...open, pr(9, { state: 'merged', mergedAt: NOW - 5 }), pr(8, { state: 'merged', sessions: [{ key: 's1', viaHelper: true }] as PrItem['sessions'] })], acts: { onShow } });
    const icon = host.querySelector<HTMLElement>('.ca-rowend-pr')!;
    icon.getClientRects = () => [new DOMRect(40, 40, 28, 20)] as unknown as DOMRectList;
    act(() => {
      icon.dispatchEvent(new MouseEvent('mouseover', { bubbles: true }));
      vi.advanceTimersByTime(500);
    });
    const card = document.querySelector('.ca-prscard')!;
    const titles = () => [...card.querySelectorAll('.ca-prscard-title')].map((t) => t.textContent);
    expect(card.querySelector('.ca-hovercard-head')?.textContent).toBe('2 open PRs');
    expect(titles()).toEqual(['Change 2', 'Change 1']);
    const fold = card.querySelector<HTMLButtonElement>('.ca-prscard-fold')!;
    expect(fold.textContent).toBe('1 merged');
    act(() => fold.click());
    expect(titles()).toEqual(['Change 2', 'Change 1', 'Change 9']);
    act(() => card.querySelector<HTMLButtonElement>('.ca-prscard-main')!.click());
    expect(onShow).toHaveBeenCalledWith(open[1]);
    expect(document.querySelector('.ca-prscard')).toBeNull();
  });
});
