// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { act, engine } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import * as fx from '../testing/fixtures';
import { ALL_PROJECTS } from './ProjectSwitcher';
import { ProjectIcons, projectIconMap, ProjectShown } from './ProjectSaid';
import type { BotItem, SideGlance } from '../types';
import { BotChip, BotPanel } from './BotFace';
import { SessionHeader } from './SessionHeader';

// A panel's head (PanelHead.tsx) measures its line with ResizeObserver, which jsdom omits.
if (typeof globalThis.ResizeObserver === 'undefined') {
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}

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

  it('heads a bot’s session with its face, how it stands at its corner, in place of a session’s status and emblem', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const lane = fx.lane({ id: '/r/app', project: 'Northwind' });
    const bot = { id: 'b-sec', slug: 'security', name: 'Security', n: 2, current: true };
    const emblem = { emoji: '🛡️', name: 'Security' };
    const header = (over: Parameters<typeof fx.session>[0], more = {}) => <SessionHeader lane={lane} session={fx.session(over)} apps={fx.board().apps} now={fx.NOW} onOpen={() => {}} {...more} />;
    const mark = () => el.querySelector<HTMLElement>('.ca-sessinsp-top > .ca-botmark')!;

    act(() => root.render(header({ bot, emblem })));
    expect(mark().querySelector('.ca-emblem')?.textContent).toBe('🛡️');
    expect(mark().querySelector('.ca-botmark-badge > svg.ca-glyph')).not.toBeNull();
    expect(el.querySelector('.ca-sessinsp-top > :is(.ca-emblem, .ca-glyph)')).toBeNull();
    // Its handle and which of its sessions this is are its tooltip's: no chip says them.
    expect(mark().title).toBe('bot:security\nSession 2 of the bot Security.');
    expect(el.querySelector('.ca-botchip')).toBeNull();
    // Nothing to open where the window doesn't have its settings.
    expect(mark().tagName).toBe('SPAN');

    // A robot for one with no face of its own; an orchestrator's says what it keeps watch over.
    act(() => root.render(header({ bot, emblem: undefined, orchestrator: { schedule: 's-1', project: 'Northwind' } })));
    expect(mark().querySelector('.ca-emblem')).toBeNull();
    expect(mark().querySelector('svg.ca-icon')).not.toBeNull();
    expect(mark().title).toContain('Session 2 of the bot Security, which keeps watch over ');

    // Where the window has its settings, a click opens them.
    let opened = 0;
    act(() => root.render(header({ bot, emblem }, { bot: { id: 'b-sec' } as BotItem, onBot: () => opened++ })));
    expect(mark().title).toContain('Click to open its settings.');
    act(() => mark().click());
    expect(opened).toBe(1);

    // Any other session keeps its status and its small emblem.
    act(() => root.render(header({ emblem })));
    expect(mark()).toBeNull();
    expect(el.querySelectorAll('.ca-sessinsp-top > :is(.ca-emblem, .ca-glyph)')).toHaveLength(2);

    act(() => root.unmount());
    el.remove();
  });

  it('names the bot that keeps a dashboard by its face, or a robot, and its handle', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const bot = { id: 'b-sec', slug: 'security' };
    const chip = () => el.querySelector('button.ca-botchip')!;
    act(() => root.render(<BotChip bot={bot} face={{ emoji: '🛡️', name: 'Security' }} title="Kept by bot:security" does="show its session" onOpen={() => {}} />));
    expect(chip().querySelector('.ca-emblem')?.textContent).toBe('🛡️');
    expect(chip().querySelector('svg.ca-icon')).toBeNull();
    expect(chip().getAttribute('title')).toBe('Kept by bot:security. Click to show its session.');
    act(() => root.render(<BotChip bot={bot} title="Kept by bot:security" does="show it in Sessions" onOpen={() => {}} />));
    expect(chip().querySelector('.ca-emblem')).toBeNull();
    expect(chip().querySelector('svg.ca-icon')).not.toBeNull();
    act(() => root.unmount());
    el.remove();
  });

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

  it('shows waiting-on-helpers status in the header meta line when an idle session waits on reporting helpers', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const lane = fx.lane({ id: '/r/app', project: 'Northwind' });
    const session = fx.session({
      status: 'idle',
      waitingHelpers: { working: 2, waiting: 1, since: fx.NOW - 180_000 },
    });

    act(() => root.render(<SessionHeader lane={lane} session={session} apps={fx.board().apps} now={fx.NOW} onOpen={() => {}} />));
    const meta = el.querySelector('.ca-sessinsp-meta')?.textContent ?? '';
    expect(meta).toContain('Waiting on 3 helpers · 1 needs you · for 3m');

    act(() => root.unmount());
    el.remove();
  });

  it('places a bot’s status under its name in both SessionHeader and BotPanel', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const lane = fx.lane({ id: '/r/app', project: 'Northwind' });
    const botRef = { id: 'b-sec', slug: 'security', name: 'Security', n: 2, current: true };
    const bot: BotItem = {
      id: 'b-sec',
      slug: 'security',
      name: 'Security',
      prompt: 'Keep watch.',
      folder: '',
      account: '',
      freshAfter: '1d',
      paused: false,
      may: { send: true, start: true, wake: false },
      createdAt: 0,
      updatedAt: 0,
      n: 2,
      waiting: 0,
      triggers: [],
      past: [],
      runs: [],
      notes: '',
      status: { line: '2 at work · 1 asks you', at: fx.NOW - 60_000, session: 'claude:claude:sec' },
    };

    // SessionHeader: beside its face, its name and right under it its status.
    act(() =>
      root.render(
        <SessionHeader lane={lane} session={fx.session({ title: 'Security', bot: botRef })} bot={bot} apps={fx.board().apps} now={fx.NOW} onOpen={() => {}} />,
      ),
    );
    const title = el.querySelector('.ca-botmark + .ca-sessinsp-who > .ca-sessinsp-title');
    const status = el.querySelector('.ca-sessinsp-who > .ca-botconv-status');
    expect(status?.textContent).toBe('2 at work · 1 asks you');
    expect(title?.nextElementSibling).toBe(status);
    expect(status?.getAttribute('title')).toContain('2 at work · 1 asks you');

    // While renaming, the status leaves the name field alone.
    act(() =>
      root.render(
        <SessionHeader lane={lane} session={fx.session({ title: 'Security', bot: botRef })} bot={bot} apps={fx.board().apps} now={fx.NOW} onOpen={() => {}} renaming onRename={() => {}} />,
      ),
    );
    expect(el.querySelector('.ca-botconv-status')).toBeNull();

    // A session another took over from says so, rather than what the bot is at now.
    act(() =>
      root.render(
        <SessionHeader lane={lane} session={fx.session({ title: 'Security', bot: { ...botRef, current: false } })} bot={bot} apps={fx.board().apps} now={fx.NOW} onOpen={() => {}} />,
      ),
    );
    expect(el.querySelector('.ca-botconv-status')?.textContent).toBe('An earlier session (2)');
    expect(el.querySelector<HTMLElement>('.ca-botmark')?.title).toContain('which another has taken over from');

    // BotPanel (bot with no session): its panel's head has them the same way, and its face opens its settings.
    act(() =>
      root.render(
        <BotPanel bot={bot} session={fx.session({ title: 'Security', bot: { ...botRef, current: false } })} lane={lane} now={fx.NOW} usage={[]} lanes={[lane]} onEdit={() => {}} report={{ error: () => {}, info: () => {} }} />,
      ),
    );
    expect(el.querySelector('.ca-panelhead-name + .ca-panelhead-under > .ca-botconv-status')?.textContent).toBe('2 at work · 1 asks you');
    expect(el.querySelector<HTMLElement>('.ca-panelhead-mark > button.ca-botmark')?.title).toBe('bot:security\nThe bot Security, with no session now. Click to open its settings.');
    // What wakes it, which goes under its name while it has no status, is on the line under the head.
    expect(el.querySelector('.ca-sessinsp-meta')?.textContent).toContain('No session · writing to it starts one');

    act(() => root.unmount());
    el.remove();
  });

  it('has a chip for each dashboard its bot keeps, a click showing it in Dashboards', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const lane = fx.lane({ id: '/r/app', project: 'Northwind' });
    const botRef = { id: 'b-sec', slug: 'security', name: 'Security', n: 2, current: true };
    const kept = [
      { id: 'd-1', name: 'Obligations', project: 'Northwind' },
      { id: 'd-2', name: 'Release dashboard', project: ALL_PROJECTS },
    ];
    const bot: BotItem = { id: 'b-sec', slug: 'security', name: 'Security', prompt: '', folder: '', account: '', freshAfter: '1d', paused: false, may: { send: true, start: true, wake: false }, createdAt: 0, updatedAt: 0, n: 2, waiting: 0, triggers: [], past: [], runs: [], notes: '', dashboards: kept };
    const header = (current: boolean, b: BotItem) => <SessionHeader lane={lane} session={fx.session({ title: 'Security', bot: { ...botRef, current } })} bot={b} apps={fx.board().apps} now={fx.NOW} onOpen={() => {}} />;
    const chips = () => [...el.querySelectorAll<HTMLButtonElement>('.ca-sessinsp-links > .ca-keptchip')];

    act(() => root.render(header(true, bot)));
    // Named for what it is, unless its name says so, first of the header's chips.
    expect(chips().map((c) => c.textContent)).toEqual(['Obligations dashboard', 'Release dashboard']);
    expect(chips()[0].previousElementSibling).toBeNull();
    act(() => chips()[0].click());
    act(() => chips()[1].click());
    expect(engine.sent('show_main').map((a) => a.reveal)).toEqual(kept.map((d) => ({ kind: 'dashboard', id: d.id, project: d.project })));

    // An earlier session of the bot's keeps nothing now, and a bot that keeps none has no chip.
    act(() => root.render(header(false, bot)));
    expect(chips()).toEqual([]);
    act(() => root.render(header(true, { ...bot, dashboards: undefined })));
    expect(chips()).toEqual([]);

    // The panel of the bot while it has no session has them too.
    act(() =>
      root.render(
        <BotPanel bot={bot} session={fx.session({ title: 'Security', bot: { ...botRef, current: false } })} lane={lane} now={fx.NOW} usage={[]} lanes={[lane]} onEdit={() => {}} report={{ error: () => {}, info: () => {} }} />,
      ),
    );
    expect(chips().map((c) => c.textContent)).toEqual(['Obligations dashboard', 'Release dashboard']);

    act(() => root.unmount());
    el.remove();
  });

  it('pins Show/Hide finished outside the scrolling helper list and orders finished helpers by lastActivity', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const lane = fx.lane({ id: '/r/app', project: 'Northwind' });
    const at = (mins: number) => fx.NOW - mins * 60_000;
    const active = { lane, how: 'helper' as const, session: fx.session({ key: 'claude:claude:active', title: 'Active helper', status: 'working', startedAt: at(5), statusSince: at(5), lastActivity: at(1) }) };
    const oldAttached = { lane, how: 'helper' as const, session: fx.session({ key: 'claude:claude:attached', title: 'Asset pack brainstorming', status: 'idle', startedAt: at(10 * 24 * 60), lastActivity: at(10) }) };
    const recentIdle = { lane, how: 'helper' as const, session: fx.session({ key: 'claude:claude:idle', title: 'Log triage fix', status: 'idle', startedAt: at(60), lastActivity: at(45) }) };

    act(() =>
      root.render(
        <SessionHeader
          lane={lane}
          session={fx.session({ key: 'claude:claude:boss', title: 'Boss' })}
          lineage={{ from: null, to: [recentIdle, oldAttached, active], runs: [], sides: [], starting: [] }}
          apps={fx.board().apps}
          now={fx.NOW}
          onOpen={() => {}}
        />,
      ),
    );

    const kids = el.querySelector('.ca-sessinsp-kids')!;
    const more = el.querySelector<HTMLButtonElement>('.ca-sessinsp-kids-more')!;
    expect(more.textContent?.trim()).toBe('Show 2 finished');
    // The toggle lives outside the scrollable `.ca-sessinsp-kids` container so it stays visible when scrolled.
    expect(kids.contains(more)).toBe(false);
    expect(more.classList.contains('has-above')).toBe(true);
    expect(kids.nextElementSibling).toBe(more);

    act(() => more.click());
    expect(more.textContent?.trim()).toBe('Hide finished');
    expect(kids.contains(more)).toBe(false);
    const titles = [...el.querySelectorAll('.ca-sessinsp-kids .ca-sessinsp-kin-title')].map((n) => n.textContent);
    expect(titles).toEqual(['Active helper', 'Asset pack brainstorming', 'Log triage fix']);

    act(() => root.unmount());
    el.remove();
  });

  it('gives a side conversation a speech bubble where a helper has its round status', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const lane = fx.lane({ id: '/r/app', project: 'Northwind' });
    const helper = { lane, how: 'helper' as const, session: fx.session({ key: 'claude:claude:h', title: 'Review the queue', status: 'working', statusSince: fx.NOW - 1000 }) };
    const side = (question: string, over: Partial<SideGlance> = {}): SideGlance => ({ id: question, question, asked: 1, running: false, open: true, startedAt: fx.NOW - 90_000, lastAt: fx.NOW - 60_000, ...over });

    act(() =>
      root.render(
        <SessionHeader
          lane={lane}
          session={fx.session({ key: 'claude:claude:boss', title: 'Boss' })}
          lineage={{ from: null, to: [helper], runs: [], sides: [side('Answering?', { running: true }), side('Unseen?', { answeredAt: fx.NOW - 1000 }), side('Seen?')], starting: [] }}
          apps={fx.board().apps}
          now={fx.NOW}
          onOpen={() => {}}
        />,
      ),
    );

    const line = (title: string) => [...el.querySelectorAll('.ca-sessinsp-kin')].find((n) => n.querySelector('.ca-sessinsp-kin-title')?.textContent === title)!;
    const glyph = (title: string) => line(title).querySelector('.ca-glyph')!;
    expect(['Answering?', 'Unseen?', 'Seen?'].map((t) => glyph(t).getAttribute('aria-label'))).toEqual(['Answering', 'Answered, and you haven’t seen it', 'Answered']);
    expect(glyph('Unseen?').classList.contains('is-unread')).toBe(true);
    // Its bubble says what it is: no icon after its title as a helper has.
    expect(line('Seen?').querySelector('.ca-icon')).toBeNull();
    expect(glyph('Review the queue').classList.contains('ca-sideglyph')).toBe(false);
    expect(line('Review the queue').querySelector('.ca-icon')).not.toBeNull();

    act(() => root.unmount());
    el.remove();
  });

  it('keeps both scroll-fade fallback classes off on a short list and toggles only clipped edges when IntersectionObserver reports overflow', () => {
    const origIO = globalThis.IntersectionObserver;
    const origCSS = globalThis.CSS;
    let notify: ((entries: Array<{ target: Element; intersectionRatio: number }>) => void) | null = null;
    const observed: Element[] = [];
    class FakeIO {
      constructor(cb: (entries: Array<{ target: Element; intersectionRatio: number }>) => void) {
        notify = cb;
      }
      observe(target: Element) {
        observed.push(target);
      }
      disconnect() {}
    }
    // Simulate a WebView without scroll-driven animations (e.g. Safari 18).
    Object.defineProperty(globalThis, 'CSS', { value: { supports: () => false }, configurable: true });
    Object.defineProperty(globalThis, 'IntersectionObserver', { value: FakeIO, configurable: true });

    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const lane = fx.lane({ id: '/r/app', project: 'Northwind' });
    const at = (mins: number) => fx.NOW - mins * 60_000;
    const h1 = { lane, how: 'helper' as const, session: fx.session({ key: 'claude:claude:h1', title: 'First', status: 'working', startedAt: at(1), statusSince: at(1), lastActivity: at(1) }) };
    const h2 = { lane, how: 'helper' as const, session: fx.session({ key: 'claude:claude:h2', title: 'Second', status: 'working', startedAt: at(2), statusSince: at(2), lastActivity: at(2) }) };

    try {
      act(() =>
        root.render(
          <SessionHeader
            lane={lane}
            session={fx.session({ key: 'claude:claude:boss', title: 'Boss' })}
            lineage={{ from: null, to: [h1, h2], runs: [], sides: [], starting: [] }}
            apps={fx.board().apps}
            now={fx.NOW}
            onOpen={() => {}}
          />,
        ),
      );
      const kids = el.querySelector('.ca-sessinsp-kids')!;
      expect(observed.length).toBe(2);
      // Short list: both first and last rows fully visible -> neither edge faded.
      act(() => notify?.([{ target: observed[0], intersectionRatio: 1 }, { target: observed[1], intersectionRatio: 1 }]));
      expect(kids.classList.contains('more-start')).toBe(false);
      expect(kids.classList.contains('more-end')).toBe(false);
      // Overflow at bottom only -> only `more-end`.
      act(() => notify?.([{ target: observed[0], intersectionRatio: 1 }, { target: observed[1], intersectionRatio: 0.4 }]));
      expect(kids.classList.contains('more-start')).toBe(false);
      expect(kids.classList.contains('more-end')).toBe(true);
    } finally {
      act(() => root.unmount());
      el.remove();
      Object.defineProperty(globalThis, 'IntersectionObserver', { value: origIO, configurable: true });
      Object.defineProperty(globalThis, 'CSS', { value: origCSS, configurable: true });
    }
  });
});
