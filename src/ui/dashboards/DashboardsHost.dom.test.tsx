// @vitest-environment jsdom
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../../testing/dom';
import { menusAsked, menuWords, pick } from '../../testing/menus';
import { useDashboardsView, type DashboardsViewInput } from '../../dashboards/useDashboardsView';
import type { Dashboard, DashListed, DashSharing } from '../../types';
import { DashboardsHost } from './DashboardsHost';

// The Dashboards view's bar, over the hook the main window gives it (useDashboardsView.ts).

const listed = (id: string, name: string, over: Partial<DashListed> = {}): DashListed => ({ id, name, project: 'Northwind', pinned: false, updatedAt: 0, sections: 0, flagged: 0, stale: 0, ...over });

/** What the window's toasts said, and whether it was that something went wrong. */
const said: string[] = [];

const input: DashboardsViewInput = {
  on: true,
  view: 'dashboards',
  setView: () => {},
  current: 'Northwind',
  projects: [],
  board: null,
  boards: [],
  subjects: new Map(),
  homes: new Map(),
  reveal: { current: () => {} },
  pickProject: () => {},
  open: () => {},
  report: { error: (m) => void said.push(`error: ${m}`), info: (m) => void said.push(`info: ${m}`) },
  now: 0,
};

function Host() {
  return <DashboardsHost v={useDashboardsView(input)} />;
}

// An item's panel keeps a note to one line by measuring it with ResizeObserver, which jsdom omits.
const realResizeObserver = globalThis.ResizeObserver;
beforeEach(() => {
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
});
afterEach(() => {
  globalThis.ResizeObserver = realResizeObserver;
});

let root: Root | null = null;
/** The view over these dashboards, each with `sections`. */
async function show(all: DashListed[], sections: Dashboard['sections'] = []) {
  engine.answer('dashboards_list', all);
  engine.answer('dashboard_get', ({ id }: Record<string, unknown>): Dashboard | null => {
    const d = all.find((x) => x.id === id);
    return d ? ({ id: d.id, name: d.name, project: d.project, sections, updatedAt: 0 } as unknown as Dashboard) : null;
  });
  const made = createRoot(document.body.appendChild(document.createElement('div')));
  root = made;
  act(() => made.render(<Host />));
  await settle();
}
afterEach(() => {
  act(() => root?.unmount());
  root = null;
  said.length = 0;
});

const name = () => {
  const el = document.querySelector<HTMLButtonElement>('button.ca-dash-title');
  if (!el) throw new Error('the bar has no name to press');
  return el;
};

const button = (words: string) => {
  const el = [...document.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent === words);
  if (!el) throw new Error(`no button ${words}`);
  return el;
};
const press = async (words: string) => {
  act(() => button(words).click());
  await settle();
};

describe('the name on a dashboard’s bar', () => {
  beforeEach(() => show([listed('d-1', 'Security'), listed('d-2', 'Release health')]));

  // With the sidebar folded to its rail, no other place in the window lists the dashboards.
  it('drops the dashboards from under it, and a pick shows another', async () => {
    expect(name().textContent).toBe('Security');
    name().getBoundingClientRect = () => ({ left: 12, bottom: 30 }) as DOMRect;
    act(() => name().click());
    await settle();
    const [menu] = menusAsked();
    expect(menuWords(menu)).toEqual(['✓ Security', 'Release health', '-', 'New dashboard…']);
    expect(engine.sent('popup_menu')).toMatchObject([{ at: { Logical: { x: 12, y: 34 } } }]);

    pick(menu, 'Release health');
    await settle();
    expect(name().textContent).toBe('Release health');
  });

  it('keeps the dashboard’s own menu on a right-click', async () => {
    act(() => void name().dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
    await settle();
    expect(menuWords(menusAsked()[0])).toContain('Rename Security…');
  });
});

describe('a dashboard and its project’s team', () => {
  const would: DashSharing = { project: 'Northwind', room: 'room-1', people: ['Sam', 'Kim'], shared: false, goes: ['Vulnerabilities'], stays: [{ title: 'Recent work', why: 'live', some: false }, { title: 'Activity', why: 'boundary', some: true }] };
  const dialog = () => document.querySelector('[role="dialog"]');
  const fromMenu = async (label: string) => {
    act(() => void name().dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
    await settle();
    pick(menusAsked().at(-1)!, label);
    await settle();
  };

  it('is shared only once you’ve seen who would have what of it, with the team you were shown', async () => {
    await show([listed('d-1', 'Security', { team: { kind: 'yours' } })]);
    engine.answer('dashboard_sharing', would);
    engine.answer('team_change', null);
    expect(document.querySelector('.ca-listbar')?.textContent).not.toContain('Shared');
    await fromMenu('Share with Northwind’s team…');
    expect(engine.sent('dashboard_sharing')).toEqual([{ id: 'd-1' }]);
    const asks = dialog()?.textContent;
    expect(asks).toContain('Sam and Kim, and anyone who joins Northwind’s team later, get a copy to read');
    expect(asks).toContain('Vulnerabilities');
    expect(asks).toContain('Recent work · live sessions');
    expect(asks).toContain('Some of Activity · written in a boundary group');
    expect(engine.sent('team_change')).toEqual([]);

    engine.answer('dashboards_list', [listed('d-1', 'Security', { team: { kind: 'shared' } })]);
    await press('Share with the team');
    expect(engine.sent('team_change')).toEqual([{ project: 'Northwind', room: 'room-1', change: { kind: 'dashboard', id: 'd-1', shared: true } }]);
    expect(dialog()).toBeNull();
    expect(button('Shared')).toBeTruthy();
    expect(said).toEqual(['info: Shared Security with Northwind’s team.']);
  });

  it('says it’s shared on its bar, where a click stops it', async () => {
    await show([listed('d-1', 'Security', { team: { kind: 'shared' } })]);
    engine.answer('dashboard_sharing', { ...would, shared: true });
    engine.answer('team_change', null);
    await press('Shared');
    expect(dialog()?.textContent).toContain('Sam and Kim have copies to read');
    await press('Stop sharing');
    expect(engine.sent('team_change')).toMatchObject([{ change: { kind: 'dashboard', id: 'd-1', shared: false } }]);
  });

  it('keeps the dialog up, saying why, when it can’t be shared', async () => {
    await show([listed('d-1', 'Security', { team: { kind: 'yours' } })]);
    engine.answer('dashboard_sharing', would);
    engine.answer('team_change', () => Promise.reject(new Error('It’s over 1 MB')));
    await fromMenu('Share with Northwind’s team…');
    await press('Share with the team');
    expect(dialog()?.querySelector('[role="alert"]')?.textContent).toContain('It’s over 1 MB');
  });

  it('says the team’s copy is behind when it is', async () => {
    await show([listed('d-1', 'Security', { team: { kind: 'shared', trouble: 'It’s over 1 MB.' } })]);
    expect(button('Shared, behind').title).toContain('It’s over 1 MB');
  });

  it('is only to read when it’s a teammate’s, and says whose', async () => {
    const note = { id: 'summary', title: 'Summary', width: 'auto', content: { kind: 'items', groupBy: 'none', items: [{ id: 'a', title: 'Webhooks are unsigned', tags: [], links: [], flag: false, log: [] }] }, written: { by: { kind: 'teammate', name: 'Sam' }, at: 0, rev: 1 }, history: [], trends: {} };
    await show([listed('@team:r:o:d', 'Security · Sam', { team: { kind: 'theirs', by: 'Sam' } })], [note as unknown as Dashboard['sections'][number]]);
    engine.answer('show_quick', null);
    const bar = document.querySelector('.ca-listbar');
    expect(bar?.textContent).toContain('Read only');
    expect(bar?.querySelector('[title^="Sam shares this with the team"]')).toBeTruthy();
    expect(document.querySelector('[aria-label="Summary\'s menu"]')).toBeNull();
    act(() => document.querySelector<HTMLElement>('.ca-dash-item')?.click());
    await settle();
    expect(document.querySelector('.ca-dash-panel')?.textContent).toContain('Written by Sam');
    act(() => [...document.querySelectorAll<HTMLButtonElement>('.ca-dash-panel button')].find((b) => /^Start\b.*\bsession\b/.test(b.textContent ?? ''))?.click());
    await settle();
    const asked = JSON.stringify(engine.sent('show_quick'));
    // Neither its long id nor its owner's name, which is theirs to choose, is outside the quote.
    expect(asked).toContain('An item from a teammate’s dashboard. All that');
    expect(asked).not.toContain('@team:');
  });

  it('says nothing of writing on a teammate’s that has nothing to read', async () => {
    await show([listed('@team:r:o:d', 'Security · Sam', { team: { kind: 'theirs', by: 'Sam' } })]);
    expect(document.querySelector('.ca-dash-empty')?.textContent).toContain('Nothing on it to read yet');
    expect(document.querySelector('.ca-dash-empty')?.textContent).not.toContain('dashboard put');
  });
});
