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
import { RowEnd, shortRepo } from './RowEnd';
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
    return <RowEnd s={s} lane={l} now={NOW} prs={useRowPrs(prs)} prActs={acts} place named={false}>{null}</RowEnd>;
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

  it('says the repo in words under one project, less the project’s name', () => {
    expect(mount({ shown: 'Northwind' }).textContent).toBe('app');
    expect([shortRepo('northwind-api', 'Northwind'), shortRepo('northwind', 'Northwind'), shortRepo('tools', 'Northwind')]).toEqual(['api', 'northwind', 'tools']);
  });

  it('names the project its folder or picture stands for in the tooltip, before the path', () => {
    const place = (over: Parameters<typeof mount>[0]) => {
      const el = mount(over).querySelector<HTMLElement>('.ca-rowend-place')!;
      const said = { title: el.title, picture: !!el.querySelector('img'), words: el.textContent };
      cleanup();
      return said;
    };
    const lane = { path: '/r/app' };
    expect(place({ lane })).toEqual({ title: 'Northwind\n/r/app', picture: false, words: '' });
    expect(place({ lane, icon: 'data:image/png;base64,AA==' })).toEqual({ title: 'Northwind\n/r/app', picture: true, words: '' });
    expect(place({ lane: { project: 'Elsewhere', path: '/r/notes' } }).title).toBe('Elsewhere\n/r/notes');
    // One that leads a project says which already, and under one project every row is its.
    expect(place({ lane, session: { orchestrator: { project: 'Northwind' } } as Partial<Session> }).title).toBe('The orchestrator for Northwind');
    expect(place({ lane, shown: 'Northwind' }).title).toBe('/r/app');
  });

  it('shows the PR that needs something most, what holds it up, and how many are open', () => {
    const host = mount({ prs: [pr(1), pr(2, { checks: { passed: 1, failed: 1, pending: 0 } as PrItem['checks'] }), pr(3, { state: 'approved' })] });
    expect(host.querySelector('.ca-rowend-word')?.textContent).toBe('1 check fails');
    expect(host.querySelector('.ca-rowend-pr .ca-prglyph')?.className).toContain('is-alert');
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
