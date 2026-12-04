// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { act } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import * as fx from '../testing/fixtures';
import { ALL_PROJECTS } from './ProjectSwitcher';
import { ProjectIcons, projectIconMap, ProjectShown } from './ProjectSaid';
import { SessionHeader } from './SessionHeader';

// The header's place (its worktree, after the status) leads with one icon: its project's org
// avatar where the window says the project and has one, else the folder. The two side by side
// said the same thing twice.

const ICON = 'data:image/png;base64,iVBORw0KGgo=';
const ICONS = projectIconMap([
  { name: 'Northwind', icon: ICON },
  { name: 'Atlas', icon: null },
]);

function place(project: string, shown: string | null) {
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  const lane = fx.lane({ id: '/r/app', project });
  act(() =>
    root.render(
      <ProjectShown.Provider value={shown}>
        <ProjectIcons.Provider value={ICONS}>
          <SessionHeader lane={lane} session={fx.session()} apps={fx.board().apps} now={fx.NOW} onOpen={() => {}} onShowLane={() => {}} />
        </ProjectIcons.Provider>
      </ProjectShown.Provider>,
    ),
  );
  const at = el.querySelector('.ca-sessinsp-lane')!;
  const seen = {
    avatars: [...at.querySelectorAll('img.ca-projicon')].map((img) => img.getAttribute('src')),
    folders: at.querySelectorAll('svg.ca-icon').length,
    project: at.querySelector('.ca-projprefix-name')?.textContent ?? null,
  };
  act(() => root.unmount());
  el.remove();
  return seen;
}

describe('the session header’s place', () => {
  it('leads with the org avatar in the folder’s stead, once', () => {
    expect(place('Northwind', ALL_PROJECTS)).toEqual({ avatars: [ICON], folders: 0, project: 'Northwind' });
  });

  it('keeps the folder for a project without an avatar', () => {
    expect(place('Atlas', ALL_PROJECTS)).toEqual({ avatars: [], folders: 1, project: 'Atlas' });
  });

  it('keeps the folder where the window lists that project and doesn’t say it', () => {
    expect(place('Northwind', 'Northwind')).toEqual({ avatars: [], folders: 1, project: null });
  });

  it('does not render turn-blocker banners inside the header', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const lane = fx.lane({ id: '/r/app', project: 'Northwind' });
    const session = fx.session({
      status: 'error',
      apiError: { at: fx.NOW - 60_000, said: '529 Overloaded' },
      limit: { meter: 'week', resetsAt: fx.NOW + 3_600_000, at: fx.NOW - 60_000, moveTo: null },
      cutOff: fx.NOW - 60_000,
    });
    act(() => root.render(<SessionHeader lane={lane} session={session} apps={fx.board().apps} now={fx.NOW} onOpen={() => {}} />));
    expect(el.querySelector('.ca-blocker')).toBeNull();
    expect(el.querySelector('[role="note"]')).toBeNull();
    act(() => root.unmount());
    el.remove();
  });
});

describe('the session header’s browser tab chips', () => {
  it('renders open and closed browser tab chips, expands overflow, and opens stable tab targets', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const lane = fx.lane({ id: '/r/app', project: 'Northwind' });
    const tabs = [
      { browser: 'chrome' as const, tabId: '412', windowId: null, url: 'http://localhost:5173/welcome', title: 'Welcome to Northwind', profile: 'Work', profileDir: 'Profile 1', open: true, at: fx.NOW - 60_000 },
      { browser: 'chrome' as const, tabId: '413', windowId: null, url: 'https://admin.northwind.test/users', title: 'Users', profile: 'Work', profileDir: 'Profile 1', open: true, at: fx.NOW - 120_000 },
      { browser: 'chrome' as const, tabId: '414', windowId: null, url: 'https://docs.northwind.test/api', title: '', profile: 'Work', profileDir: 'Profile 1', open: true, at: fx.NOW - 180_000 },
      { browser: 'chrome' as const, tabId: null, windowId: null, url: 'https://status.northwind.test', title: 'Status', profile: 'Work', profileDir: 'Profile 1', open: false, at: fx.NOW - 240_000 },
    ];
    const session = fx.session({ key: 'claude:claude:tab-sess', browserTabs: tabs });
    const opened: string[] = [];

    act(() =>
      root.render(
        <SessionHeader lane={lane} session={session} apps={fx.board().apps} now={fx.NOW} onOpen={(id) => opened.push(id)} />,
      ),
    );

    const chips = () => [...el.querySelectorAll<HTMLButtonElement>('.ca-sessinsp-links .ca-tabchip')];
    expect(chips().length).toBe(3);
    expect(chips().map((c) => c.querySelector('.ca-tabchip-title')?.textContent)).toEqual(['Welcome to Northwind', 'Users', 'docs.northwind.test/api']);
    expect(chips()[0].classList.contains('is-open')).toBe(true);
    expect(chips()[0].querySelector('.ca-tabchip-profile')?.textContent).toBe('Work');
    expect(chips()[0].title).toContain('http://localhost:5173/welcome');
    expect(chips()[0].title).toContain('Last reported open in Chrome (Work)');
    expect(chips()[0].title).toContain('Click to show or reopen this tab in Chrome (Work).');
    expect(chips()[2].title).toContain('https://docs.northwind.test/api');

    act(() => chips()[1].click());
    expect(opened).toEqual(['s|claude:claude:tab-sess|tab:id:413']);

    const more = el.querySelector<HTMLButtonElement>('.ca-sessinsp-links .ca-sessinsp-more')!;
    expect(more.textContent).toBe('+1');
    expect(more.title).toContain('https://status.northwind.test');
    act(() => more.click());

    expect(chips().length).toBe(4);
    expect(chips()[3].classList.contains('is-closed')).toBe(true);
    expect(chips()[3].title).toContain('https://status.northwind.test');
    expect(chips()[3].title).toContain('Click to reopen it in Chrome (Work).');
    act(() => chips()[3].click());
    expect(opened).toEqual(['s|claude:claude:tab-sess|tab:id:413', 's|claude:claude:tab-sess|tab:url:https%3A%2F%2Fstatus.northwind.test']);

    act(() => root.unmount());
    el.remove();
  });

  it('keeps remote loopback tabs non-interactive while allowing remote public web tabs', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const lane = fx.lane({ id: 'mac2:/r/app', project: 'Northwind' });
    const tabs = [
      { browser: 'chrome' as const, tabId: '412', windowId: null, url: 'http://localhost:5173/welcome', title: 'Local Dev', profile: 'Work', profileDir: 'Profile 1', open: true, at: fx.NOW - 60_000 },
      { browser: 'chrome' as const, tabId: '413', windowId: null, url: 'https://admin.northwind.test/users', title: 'Admin', profile: 'Work', profileDir: 'Profile 1', open: true, at: fx.NOW - 60_000 },
    ];
    const session = fx.session({ key: 'mac2:claude:claude:tab-sess', browserTabs: tabs });
    const device = { key: 'mac2-key', short: 'mac2', name: 'Studio', color: 'blue', online: true, via: null, since: fx.NOW - 60_000, lastSeen: fx.NOW, remoteControl: true, app: '0.40', linkedBack: true, loading: false, usage: [], kind: 'mac', projects: [] };
    const opened: string[] = [];

    act(() =>
      root.render(
        <SessionHeader lane={lane} session={session} apps={fx.board().apps} now={fx.NOW} device={device} onOpen={(id) => opened.push(id)} />,
      ),
    );

    const chips = [...el.querySelectorAll<HTMLElement>('.ca-sessinsp-links .ca-tabchip')];
    expect(chips.length).toBe(2);
    // Remote loopback tab renders as a non-interactive <span> with no context menu.
    expect(chips[0].tagName).toBe('SPAN');
    expect(chips[0].title).toContain('Local to that device');
    const ctxEvent = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
    chips[0].dispatchEvent(ctxEvent);
    expect(ctxEvent.defaultPrevented).toBe(false);
    // Remote public URL renders as an interactive <button> that opens in the local browser.
    expect(chips[1].tagName).toBe('BUTTON');
    expect(chips[1].title).toContain('Click to open it in the browser.');
    expect(opened).toEqual([]);

    act(() => root.unmount());
    el.remove();
  });
});
