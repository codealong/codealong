// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { act } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import * as fx from '../testing/fixtures';
import { sessionActions } from '../menus';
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
});

describe('the session header’s account limit banner', () => {
  it('shows the warning banner with snooze and move actions when the account is at its limit', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const lane = fx.lane({ id: '/r/app', project: 'Northwind' });
    const session = fx.session({ account: 'claude-work', status: 'idle', limit: undefined });
    const resetsAt = fx.NOW + 9 * 3_600_000;
    let snoozedUntil: number | null = null;
    let moved = false;
    act(() =>
      root.render(
        <SessionHeader
          lane={lane}
          session={session}
          apps={fx.board().apps}
          now={fx.NOW}
          onOpen={() => {}}
          onShowLane={() => {}}
          onMove={() => {
            moved = true;
          }}
          actions={{
            askAside: () => {},
            copyId: { label: 'Copy ID', run: () => {} },
            snoozeUntil: (until) => {
              snoozedUntil = until;
            },
          }}
          accountLimit={{ account: 'claude-work', meter: 'week', resetsAt, spendCapped: false, refused: false }}
        />,
      ),
    );
    const banner = el.querySelector('.ca-sessinsp-limit.is-warn');
    expect(banner).not.toBeNull();
    const words = banner!.querySelector('.ca-sessinsp-limit-words')!;
    expect(words.textContent).toBe('claude-work at weekly limit · lifts in 9h');
    expect(words.getAttribute('title')).toContain('Starting a new turn will hit it unless you move to another account.');
    const buttons = [...banner!.querySelectorAll('button')];
    expect(buttons.map((b) => b.textContent)).toEqual(['Snooze until it lifts', 'Move…']);
    act(() => buttons[0].click());
    expect(snoozedUntil).toBe(resetsAt);
    act(() => buttons[1].click());
    expect(moved).toBe(true);
    act(() => root.unmount());
    el.remove();
  });

  it('does not show the account limit banner when the session already stopped at its own limit or is working', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const lane = fx.lane({ id: '/r/app', project: 'Northwind' });
    const resetsAt = fx.NOW + 3 * 3_600_000;
    const accountLimit = { account: 'claude-work', meter: 'week', resetsAt, spendCapped: false, refused: false };

    act(() =>
      root.render(
        <SessionHeader
          lane={lane}
          session={fx.session({
            account: 'claude-work',
            status: 'error',
            limit: { meter: 'week', resetsAt, at: fx.NOW - 60_000, moveTo: null },
          })}
          apps={fx.board().apps}
          now={fx.NOW}
          onOpen={() => {}}
          accountLimit={accountLimit}
        />,
      ),
    );
    expect(el.querySelectorAll('.ca-sessinsp-limit').length).toBe(1);
    expect(el.querySelector('.ca-sessinsp-limit.is-warn')).toBeNull();

    act(() =>
      root.render(
        <SessionHeader
          lane={lane}
          session={fx.session({ account: 'claude-work', status: 'working' })}
          apps={fx.board().apps}
          now={fx.NOW}
          onOpen={() => {}}
          accountLimit={accountLimit}
        />,
      ),
    );
    expect(el.querySelector('.ca-sessinsp-limit')).toBeNull();

    act(() => root.unmount());
    el.remove();
  });
});

describe('the session header’s cut-off banner', () => {
  it('offers Carry on for a cut-off Codealong-hosted session with a hosted tooltip', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const lane = fx.lane({ id: '/r/app', project: 'Northwind' });
    const session = fx.session({
      key: 'antigravity:antigravity:h1',
      id: 'h1',
      harness: 'antigravity',
      account: 'antigravity',
      status: 'error',
      live: false,
      pid: null,
      hosted: true,
      cutOff: fx.NOW - 60_000,
    });
    const actions = sessionActions(lane, session, { report: { error: () => {}, info: () => {} }, open: () => {}, terminal: 'Ghostty' });
    const runSpy = vi.fn();
    expect(actions.carryOn?.label).toBe('Carry on');
    actions.carryOn = { label: actions.carryOn!.label, run: runSpy };

    act(() =>
      root.render(
        <SessionHeader
          lane={lane}
          session={session}
          apps={fx.board().apps}
          now={fx.NOW}
          onOpen={() => {}}
          onShowLane={() => {}}
          onMove={() => {}}
          actions={actions}
        />,
      ),
    );
    const banner = el.querySelector('.ca-sessinsp-limit');
    expect(banner).not.toBeNull();
    expect(banner!.querySelector('.ca-sessinsp-limit-words')?.textContent).toBe('Cut off partway');
    const buttons = [...banner!.querySelectorAll('button')];
    expect(buttons.map((b) => b.textContent)).toEqual(['Carry on', 'Move…']);
    expect(buttons[0].getAttribute('title')).toBe('It’s sent a message saying its last turn was cut off, to carry on where it left off');
    act(() => buttons[0].click());
    expect(runSpy).toHaveBeenCalledTimes(1);

    act(() => root.unmount());
    el.remove();
  });
});
