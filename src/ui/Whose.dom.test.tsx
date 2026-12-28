// @vitest-environment jsdom
// Whose rows a list shows, over every list that asks: the words and their order are whose.ts's, and
// each page's control is mounted here as its bar has it, so none can come to say it its own way.
import { act, engine, settle } from '../testing/dom';
import type { ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ProjectSummary, TeamView } from '../types';
import type { useTeammates } from '../useTeammates';
import { BarChoices } from './ListBar';
import { ProjectTeam, TodoScope } from './ProjectTeam';
import { PrsWhose } from './PrsView';
import { PeopleFilter } from './TeamSessions';

let cleanup: (() => void) | null = null;
afterEach(() => {
  cleanup?.();
  cleanup = null;
});

function mount(what: ReactNode): HTMLElement {
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  act(() => root.render(what));
  cleanup = () => {
    act(() => root.unmount());
    host.remove();
  };
  return host;
}

const buttons = (host: HTMLElement) => [...host.querySelectorAll<HTMLButtonElement>('.ca-whose button')];
/** Its choices as they read, without their counts. */
const words = (host: HTMLElement) => buttons(host).map((b) => b.firstChild!.textContent).join(' | ');
const picked = (host: HTMLElement) => buttons(host).filter((b) => (b.getAttribute('aria-pressed') ?? b.getAttribute('aria-selected')) === 'true').map((b) => b.firstChild!.textContent);
const press = (host: HTMLElement, word: string) => act(() => buttons(host).find((b) => b.firstChild!.textContent === word)!.click());

function sessions(on: string[], toggle = vi.fn()) {
  const team = { people: new Map([['sam', 'Sam'], ['maya', 'Maya']]), picked: on, toggle } as unknown as ReturnType<typeof useTeammates>;
  return { host: mount(<PeopleFilter team={team} />), toggle };
}

function prs(onPick = vi.fn()) {
  return { host: mount(<PrsWhose tab="all" counts={{ all: 3, mine: 1, others: 2 }} onPick={onPick} />), onPick };
}

async function todos(shared: boolean, personal = vi.fn(), show = vi.fn()) {
  const view = {
    me: 'me', host: 'me', room: 'r', waiting: false, online: true, pending: [], channels: ['general'], members: [{ id: 'me', name: 'Alex', comment: true }],
    active: [], messages: [], queued: [], unread: [], localKeys: {}, error: null, options: {},
  } as unknown as TeamView;
  engine.answer('team_view', () => view);
  const host = mount(
    <ProjectTeam project="Kestrel" projects={[{ name: 'Kestrel' }] as unknown as ProjectSummary[]} shown={shared} show={show} personal={personal} showPull={() => {}} homeOf={() => undefined} onShow={() => {}} onShowShared={() => {}} onNew={() => {}} report={() => {}} ask={null} asked={() => {}}>
      <TodoScope shared={shared} />
    </ProjectTeam>,
  );
  await settle();
  return { host, personal, show };
}

describe('whose rows a list shows', () => {
  it('reads alike over Sessions, PRs and Todo: yours first, everyone’s last', async () => {
    expect(words(sessions(['mine']).host)).toBe('Mine | Sam | Maya | All');
    cleanup?.();
    expect(words(prs().host)).toBe('Mine | Others | All');
    cleanup?.();
    expect(words((await todos(false)).host)).toBe('Mine | Team');
  });

  it('is said once, named for what the list holds', async () => {
    const named = (host: HTMLElement) => [...host.querySelectorAll('[aria-label^="Whose"]')].map((el) => `${el.getAttribute('role')} ${el.getAttribute('aria-label')}`);
    expect(named(sessions(['mine']).host)).toEqual(['group Whose sessions']);
    cleanup?.();
    expect(named(prs().host)).toEqual(['tablist Whose PRs']);
    cleanup?.();
    expect(named((await todos(false)).host)).toEqual(['group Whose todos']);
  });

  it('takes several people at once over Sessions, All while nobody is picked', () => {
    const several = sessions(['mine', 'sam']);
    expect(picked(several.host)).toEqual(['Mine', 'Sam']);
    for (const word of ['Mine', 'Maya', 'All']) press(several.host, word);
    expect(several.toggle.mock.calls).toEqual([['mine'], ['maya'], ['all']]);
    cleanup?.();
    expect(picked(sessions([]).host)).toEqual(['All']);
  });

  it('is tabs over PRs, each the list’s and with how many need you', () => {
    const { host, onPick } = prs();
    expect(picked(host)).toEqual(['All']);
    expect(buttons(host).map((b) => [b.id, b.getAttribute('aria-controls'), b.textContent])).toEqual([
      ['ca-prtabs-mine-tab', 'ca-prtabs-mine', 'Mine1'],
      ['ca-prtabs-others-tab', 'ca-prtabs-others', 'Others2'],
      ['ca-prtabs-all-tab', 'ca-prtabs-all', 'All3'],
    ]);
    press(host, 'Others');
    act(() => void buttons(host)[2].dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true, cancelable: true })));
    expect(onPick.mock.calls).toEqual([['others'], ['others']]);
  });

  it('goes between your todos and the team’s over Todo', async () => {
    const yours = await todos(false);
    expect(picked(yours.host)).toEqual(['Mine']);
    press(yours.host, 'Team');
    expect(yours.show).toHaveBeenCalledTimes(1);
    expect(yours.personal).not.toHaveBeenCalled();
    cleanup?.();
    const team = await todos(true);
    expect(picked(team.host)).toEqual(['Team']);
    press(team.host, 'Mine');
    expect(team.personal).toHaveBeenCalledTimes(1);
  });
});

describe('the choices in a list’s head', () => {
  it('say no count of 0, as tabs or as buttons', () => {
    const choices = [{ id: 'all', label: 'All', count: 0 }, { id: 'unread', label: 'Unread', count: 4 }];
    for (const tabs of [undefined, 'ca-made-up']) {
      const host = mount(<BarChoices label="Which" choices={choices} picked={['all']} onPick={() => {}} tabs={tabs} />);
      expect([...host.querySelectorAll('.ca-tab-count')].map((n) => n.textContent)).toEqual(['4']);
      cleanup?.();
    }
  });
});
