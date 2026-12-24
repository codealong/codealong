// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import * as fx from '../testing/fixtures';
import { reloadWindow } from '../reload';
import { standIn } from '../teamPrs';
import type { PrItem } from '../types';
import { NamedPr } from './NamedPr';
import { PrInspector, showPrTab } from './PrInspector';

// The strip over the panel measures itself with ResizeObserver, which jsdom omits.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

const none = () => {};
const report = { error: none, info: none };
const itemOf = (pr: PrItem) => ({ kind: 'pr' as const, key: pr.key, pr, lane: null, sessions: [], places: [], primary: null });

let up: { root: Root; el: HTMLElement } | null = null;
async function mount(ui: React.ReactNode) {
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  up = { root, el };
  act(() => root.render(ui));
  await settle();
  await settle();
  return el;
}
afterEach(() => {
  if (up) {
    act(() => up?.root.unmount());
    up.el.remove();
  }
  up = null;
});

const named = (number: number) => <NamedPr item={itemOf(standIn('Northwind', 'northwind/shop', number))} whole={(pr) => <p>{`${pr.title} in ${pr.project}`}</p>} />;
const card = (number: number, over: Partial<PrItem> = {}) => fx.prItem({ key: `northwind/shop#${number}`, repoSlug: 'northwind/shop', number, title: 'Print gift cards', ...over });

describe('a PR a team’s talk names that the board doesn’t list', () => {
  it('stays the team’s project’s where there’s no checkout to say whose it is', async () => {
    // Else what may read its comments would be the default's to say, not the project's.
    engine.answer('pr_card', card(41, { project: '' }));
    expect((await mount(named(41))).textContent).toBe('Print gift cards in Northwind');
  });

  it('is read again as the window reloads, after GitHub didn’t show it', async () => {
    engine.answer('pr_card', () => Promise.reject('no answer'));
    const el = await mount(named(42));
    expect(el.textContent).toContain('GitHub won’t show you this PR: no answer');
    engine.answer('pr_card', card(42, { project: 'Northwind' }));
    act(() => reloadWindow({ usage: false }));
    await settle();
    await settle();
    expect(el.textContent).toBe('Print gift cards in Northwind');
  });

  it('keeps the answer to the reload, not one asked for before it that comes after', async () => {
    let before!: (pr: PrItem) => void;
    engine.answer('pr_card', () => new Promise<PrItem>((resolve) => (before = resolve)));
    const el = await mount(named(43));
    engine.answer('pr_card', card(43, { title: 'New title', project: 'Northwind' }));
    act(() => reloadWindow({ usage: false }));
    await settle();
    before(card(43, { title: 'Old title', project: 'Northwind' }));
    await settle();
    expect(el.textContent).toBe('New title in Northwind');
  });
});

describe('its panel', () => {
  const panel = async (number: number, unlisted: boolean) => {
    const file = { path: 'src/till.ts', previous: null, status: 'modified', additions: 1, deletions: 0, patch: '@@ -1 +1 @@\n-a\n+b' };
    engine.answer('pr_detail', { bodyHtml: '', mergeable: 'MERGEABLE', commits: 1, reviews: [], requested: [], comments: [], files: [file], moreFiles: false });
    const account = fx.startAccount({ name: 'claude' });
    engine.answer('start_options', { accounts: [account], groups: [] });
    const pr = card(number);
    showPrTab(pr.key, 'changes');
    const apps = { ...fx.board().apps, diffEditor: { id: 'zed', name: 'Zed' } } as never;
    const el = await mount(<PrInspector item={itemOf(pr)} unlisted={unlisted} now={fx.NOW} report={report} apps={apps} lanes={[]} usage={[]} onShowSession={none} onOpenSession={none} onShowLane={none} onLaneMenu={none} onSessionMenu={none} />);
    return { ask: [...el.querySelectorAll('.ca-prreview-sides button')].map((b) => b.textContent), zed: el.innerHTML.includes('Zed') };
  };

  it('has no Ask and no editor, which go by the board’s record of a PR', async () => {
    expect(await panel(51, true)).toEqual({ ask: [], zed: false });
  });

  it('has both where the board lists it', async () => {
    expect(await panel(52, false)).toEqual({ ask: ['Review', 'Ask'], zed: true });
  });
});
