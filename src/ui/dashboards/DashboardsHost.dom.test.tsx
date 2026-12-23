// @vitest-environment jsdom
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../../testing/dom';
import { menusAsked, menuWords, pick } from '../../testing/menus';
import { useDashboardsView, type DashboardsViewInput } from '../../dashboards/useDashboardsView';
import type { Dashboard, DashListed } from '../../types';
import { DashboardsHost } from './DashboardsHost';

// The Dashboards view's bar, over the hook the main window gives it (useDashboardsView.ts).

const listed = (id: string, name: string, over: Partial<DashListed> = {}): DashListed => ({ id, name, project: 'Northwind', pinned: false, updatedAt: 0, sections: 0, flagged: 0, stale: 0, ...over });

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
  setToast: () => {},
  now: 0,
};

function Host() {
  return <DashboardsHost v={useDashboardsView(input)} />;
}

let root: Root;
beforeEach(async () => {
  const all = [listed('d-1', 'Security'), listed('d-2', 'Release health')];
  engine.answer('dashboards_list', all);
  engine.answer('dashboard_get', ({ id }: Record<string, unknown>): Dashboard | null => {
    const d = all.find((x) => x.id === id);
    return d ? ({ id: d.id, name: d.name, project: d.project, sections: [], updatedAt: 0 } as unknown as Dashboard) : null;
  });
  root = createRoot(document.body.appendChild(document.createElement('div')));
  act(() => root.render(<Host />));
  await settle();
});
afterEach(() => act(() => root.unmount()));

const name = () => {
  const el = document.querySelector<HTMLButtonElement>('button.ca-dash-title');
  if (!el) throw new Error('the bar has no name to press');
  return el;
};

describe('the name on a dashboard’s bar', () => {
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
