// @vitest-environment jsdom
import { createRoot } from 'react-dom/client';
import type { ReactNode } from 'react';
import { describe, expect, it } from 'vitest';
import { act } from '../testing/dom';
import * as fx from '../testing/fixtures';
import { schedulesIn, type HelperCount, type RunCount, type SideCount } from '../boardLists';
import type { snoozedWords } from '../snooze';
import { ALL_PROJECTS } from '../quick';
import { blankSchedule } from '../schedules';
import type { ScheduleItem } from '../types';
import { GroupBlock, type GroupActs } from './Groups';
import { AgentRow, SidesChip } from './LaneRow';
import { PinnedSection, snoozedPinsOf } from './PinnedSection';
import { ProjectIcons, projectIconMap, ProjectShown } from './ProjectSaid';
import { RepoChip, WorktreeChip } from './primitives';
import { PrsView, type PrRowItem } from './PrsView';
import { SchedulesView } from './SchedulesView';
import { TodoView } from './TodoView';

const ICON_A = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUg==';
const ICON_N = 'data:image/png;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7';

const ICONS = projectIconMap([
  { name: 'Atlas', icon: ICON_A },
  { name: 'Northwind', icon: ICON_N },
  { name: 'Personal' },
]);

function mount(node: ReactNode, project = ALL_PROJECTS) {
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() =>
    root.render(
      <ProjectShown.Provider value={project}>
        <ProjectIcons.Provider value={ICONS}>{node}</ProjectIcons.Provider>
      </ProjectShown.Provider>,
    ),
  );
  return {
    el,
    unmount: () => {
      act(() => root.unmount());
      el.remove();
    },
  };
}

const glance = (status: 'needs' | 'working' | 'idle', key = 'h1') => ({
  key,
  title: 'Helper',
  status,
  since: fx.NOW - 60_000,
  review: null,
  excerpt: null,
  account: 'claude',
  model: null,
  worktree: null,
  reports: false,
});

describe('WorktreeChip and RepoChip org icon & worktree naming', () => {
  it('replaces the folder icon with the project org avatar and hides disposable worktree slugs', () => {
    const disposable = fx.lane({ project: 'Northwind', repo: 'northwind', callsign: 'shimmering-greeting-dusk', origin: 'claude-app', reuse: undefined });
    const main = fx.lane({ project: 'Atlas', repo: 'atlas', callsign: 'atlas', origin: 'main', reuse: 'open' });
    const reusable = fx.lane({ project: 'Northwind', repo: 'northwind', callsign: 'kestrel', origin: 'script', reuse: 'open' });
    const noIcon = fx.lane({ project: 'Personal', repo: 'notes', callsign: 'draft-slug', origin: 'script', reuse: undefined });

    const view = mount(
      <>
        <WorktreeChip lane={disposable} short />
        <WorktreeChip lane={main} short />
        <WorktreeChip lane={main} />
        <WorktreeChip lane={reusable} short />
        <WorktreeChip lane={noIcon} short />
        <RepoChip repo="atlas" slug="atlas/atlas" project="Atlas" />
        <RepoChip repo="sdk" slug="northwind/sdk" project="Northwind" />
      </>,
    );
    try {
      const chips = [...view.el.querySelectorAll('.ca-wtchip, .ca-repochip')];
      // 0: Northwind disposable -> org avatar, NO folder svg, NO slug.
      expect(chips[0].querySelector('img.ca-projicon')?.getAttribute('src')).toBe(ICON_N);
      expect(chips[0].querySelector('svg.ca-icon')).toBeNull();
      expect(chips[0].textContent).toBe('Northwind');

      // 1: Atlas main on 1 line -> org avatar (no missing avatar bug!), NO folder svg, NO / main.
      expect(chips[1].querySelector('img.ca-projicon')?.getAttribute('src')).toBe(ICON_A);
      expect(chips[1].querySelector('svg.ca-icon')).toBeNull();
      expect(chips[1].textContent).toBe('Atlas');

      // 2: Atlas main on 2 lines -> org avatar + Atlas / main.
      expect(chips[2].querySelector('img.ca-projicon')?.getAttribute('src')).toBe(ICON_A);
      expect(chips[2].textContent).toBe('Atlas/ main');

      // 3: Northwind reusable slot -> org avatar + Northwind / kestrel, NO folder svg.
      expect(chips[3].querySelector('img.ca-projicon')?.getAttribute('src')).toBe(ICON_N);
      expect(chips[3].querySelector('svg.ca-icon')).toBeNull();
      expect(chips[3].textContent).toBe('Northwindkestrel');

      // 4: Personal (no org icon) -> falls back to folder svg, hides disposable slug.
      expect(chips[4].querySelector('img.ca-projicon')).toBeNull();
      expect(chips[4].querySelector('svg.ca-icon')).not.toBeNull();
      expect(chips[4].textContent).toBe('Personalnotes');

      // 5 & 6: RepoChip replaces book icon with org avatar and uses project casing when matching.
      expect(chips[5].querySelector('img.ca-projicon')?.getAttribute('src')).toBe(ICON_A);
      expect(chips[5].querySelector('svg.ca-icon')).toBeNull();
      expect(chips[5].textContent).toBe('Atlas');
      expect(chips[6].querySelector('img.ca-projicon')?.getAttribute('src')).toBe(ICON_N);
      expect(chips[6].querySelector('svg.ca-icon')).toBeNull();
      expect(chips[6].textContent).toBe('Northwindsdk');
    } finally {
      view.unmount();
    }
  });
});

describe('AgentRow signal cleanup', () => {
  it('counts side conversations beside a speech bubble that says how they stand', () => {
    const sides = (working: number): SideCount => ({ count: 3, working, waiting: 0, each: [glance(working ? 'working' : 'idle', 's1')] });
    const view = mount(
      <>
        <SidesChip sides={sides(1)} unread now={fx.NOW} />
        <SidesChip sides={sides(0)} unread now={fx.NOW} />
        <SidesChip sides={sides(0)} shown now={fx.NOW} />
        <SidesChip sides={sides(0)} now={fx.NOW} />
      </>,
    );
    try {
      const chips = [...view.el.querySelectorAll('.ca-sideschip')];
      // Answering, with an answer you haven't seen, and listed in full though every one is seen.
      expect(chips.map((c) => [c.querySelector('.ca-sideglyph')?.getAttribute('aria-label'), c.textContent])).toEqual([
        ['Answering', '3'],
        ['Answered, and you haven’t seen it', '3'],
        ['Answered', '3'],
      ]);
    } finally {
      view.unmount();
    }
  });

  it('says a bot is paused on the row of its session now, and not on an earlier one’s', () => {
    const row = (current: boolean, paused: boolean) => {
      const s = fx.session({ key: 'claude:a:bot', bot: { id: 'b-1', slug: 'kestrel', name: 'Kestrel', n: 2, current, paused } });
      const view = mount(<AgentRow lane={fx.lane({ sessions: [s] })} session={s} domId="row-bot" now={fx.NOW} selected={false} onSelect={() => {}} onOpen={() => {}} />);
      const chip = view.el.querySelector('.ca-pausedchip');
      const said = chip && [chip.textContent, chip.getAttribute('title')];
      view.unmount();
      return said;
    };
    expect(row(true, true)).toEqual(['Paused', 'Paused: only what you write wakes it. Its schedules are skipped, and what others send it waits until it’s resumed.']);
    expect([row(true, false), row(false, true)]).toEqual([null, null]);
  });

  it('hides finished helper/side/run chips, strips duplicate working duration, and suppresses Quiet on orchestrators', () => {
    const lane = fx.lane({ project: 'Atlas', repo: 'atlas', callsign: 'enchanted-slug', origin: 'script', reuse: undefined });
    const since = fx.NOW - 16 * 60 * 60_000 - 58 * 60_000;
    const working = fx.session({
      key: 'c:work',
      title: 'Mobile parity',
      status: 'working',
      statusSince: since,
      lastPromptAt: since,
      lastActivity: fx.NOW - 2_000,
      detail: `{for:${since}} · running \`git status\``,
      insight: { ending: 'offer' },
    });
    const orch = fx.session({
      key: 'c:orch',
      title: 'Orchestrator',
      status: 'idle',
      quiet: true,
      orchestrator: { schedule: 's-1', project: 'Atlas' },
    });
    const bot = fx.session({
      key: 'c:bot',
      title: 'Security Watch',
      status: 'idle',
      bot: { id: 'b-1', slug: 'security', name: 'Security Watch', n: 2, current: true },
      insight: { landing: 'uncommitted' },
    });
    const dirty = fx.session({
      key: 'c:dirty',
      title: 'WIP feature',
      status: 'idle',
      insight: { landing: 'uncommitted' },
    });
    const idleHelpers: HelperCount = { count: 2, working: 0, waiting: 0, each: [glance('idle', 'h1'), glance('idle', 'h2')] };
    const activeHelpers: HelperCount = { count: 2, working: 0, waiting: 1, each: [glance('needs', 'h1'), glance('idle', 'h2')] };
    const answeredSides: SideCount = { count: 4, working: 0, waiting: 0, each: [glance('idle', 's1')] };
    const doneRuns: RunCount = { count: 3, working: 0, waiting: 0, each: [glance('idle', 'r1')] };

    const view = mount(
      <>
        <AgentRow
          lane={lane}
          session={working}
          domId="row-work-idle-kids"
          now={fx.NOW}
          slim
          selected={false}
          onSelect={() => {}}
          onOpen={() => {}}
          helpers={idleHelpers}
          sides={answeredSides}
          runs={doneRuns}
        />
        <AgentRow
          lane={lane}
          session={working}
          domId="row-work-active-kids"
          now={fx.NOW}
          slim
          selected={false}
          onSelect={() => {}}
          onOpen={() => {}}
          helpers={activeHelpers}
        />
        <AgentRow
          lane={lane}
          session={working}
          domId="row-work-by-cpu"
          now={fx.NOW}
          age="cpu"
          slim
          selected={false}
          onSelect={() => {}}
          onOpen={() => {}}
        />
        <AgentRow
          lane={lane}
          session={orch}
          domId="row-orch"
          now={fx.NOW}
          slim
          selected={false}
          onSelect={() => {}}
          onOpen={() => {}}
        />
        <AgentRow
          lane={lane}
          session={bot}
          domId="row-bot"
          now={fx.NOW}
          slim
          selected={false}
          onSelect={() => {}}
          onOpen={() => {}}
        />
        <AgentRow
          lane={lane}
          session={dirty}
          domId="row-dirty"
          now={fx.NOW}
          slim
          selected={false}
          onSelect={() => {}}
          onOpen={() => {}}
        />
      </>,
    );
    try {
      const r1 = view.el.querySelector('#row-work-idle-kids')!;
      expect(r1.querySelector('.ca-helperschip')).toBeNull();
      expect(r1.querySelector('.ca-sideschip')).toBeNull();
      expect(r1.querySelector('.ca-runschip')).toBeNull();
      // Working duration moves to the age column and is stripped from detail.
      expect(r1.querySelector('.ca-seg-age')?.textContent).toBe('16h');
      expect(r1.querySelector('.ca-agentline-detail')?.textContent).toBe('running git status');
      // Sorted by CPU that column has its figure, so the detail keeps how long it's worked.
      const byCpu = view.el.querySelector('#row-work-by-cpu')!;
      expect(byCpu.querySelector('.ca-seg-age')?.textContent).toBe('');
      expect(byCpu.querySelector('.ca-agentline-detail')?.textContent).toMatch(/16h.* · running git status$/);
      // Where it is, as its project's picture or a folder: its panel names the worktree.
      expect(r1.querySelector('.ca-rowend-place :is(img, .ca-icon)')).not.toBeNull();
      expect(r1.querySelector('.ca-rowend-place')?.textContent).toBe('');

      const r2 = view.el.querySelector('#row-work-active-kids')!;
      expect(r2.querySelector('.ca-helperschip')).not.toBeNull();

      const r3 = view.el.querySelector('#row-orch')!;
      expect(r3.querySelector('.ca-quietchip')).toBeNull();

      // Bots never say how far their code got, while regular sessions still do.
      const rBot = view.el.querySelector('#row-bot')!;
      expect(rBot.querySelector('.ca-rowend-word')).toBeNull();
      const rDirty = view.el.querySelector('#row-dirty')!;
      expect(rDirty.querySelector('.ca-rowend-word')?.textContent).toBe('Not committed');
    } finally {
      view.unmount();
    }
  });
});

describe('PinnedSection reorder hint', () => {
  it('omits ReorderHint for a single pinned item and marks it hover-only for 2+ items', () => {
    const view = mount(
      <>
        <div id="one">
          <PinnedSection items={['a']} row={(x) => <div key={x}>{x}</div>} />
        </div>
        <div id="two">
          <PinnedSection items={['a', 'b']} row={(x) => <div key={x}>{x}</div>} />
        </div>
      </>,
    );
    try {
      expect(view.el.querySelector('#one .ca-keyhint')).toBeNull();
      const hint = view.el.querySelector('#two .ca-keyhint');
      expect(hint).not.toBeNull();
      expect(hint?.classList.contains('is-hover-hint')).toBe(true);
    } finally {
      view.unmount();
    }
  });
});

// Asked 2026-12-08: a snoozed pin took the room of one at work in Pinned.
describe('PinnedSection snoozed pins link', () => {
  // A snooze till its account has room, or till CI finishes, says so, as the Snooze menu does.
  it('says what ends each snooze', () => {
    const now = fx.NOW;
    const until = (snooze: Parameters<typeof snoozedWords>[0]) => snoozedPinsOf([0], () => ({ name: 'n', snooze }), false, undefined, now)?.pins[0].until;
    expect(until({ snoozedUntil: now + 31 * 86_400_000, snoozedForRoom: true })).toBe('it has room');
    expect(until({ snoozedUntil: now + 86_400_000, snoozedWake: 'checks-done' })).toBe('CI finishes');
    expect(snoozedPinsOf([], () => ({ name: 'n', snooze: {} }), false, undefined, now)).toBeUndefined();
  });
  const snoozed = (open: boolean, onToggle?: () => void) => ({ pins: [{ name: 'Kestrel pricing notes', until: 'Tue 9 AM' }], open, onToggle });

  it('counts the pins out of sight and offers a Show N snoozed / Hide snoozed link', () => {
    let toggled = 0;
    let folded = 0;
    const view = mount(
      <>
        <div id="away">
          <PinnedSection items={['a', 'b']} row={(x) => <div key={x}>{x}</div>} snoozed={snoozed(false, () => toggled++)} onToggle={() => folded++} />
        </div>
        <div id="open">
          <PinnedSection items={['a', 'b', 'c']} row={(x) => <div key={x}>{x}</div>} snoozed={snoozed(true, () => toggled++)} />
        </div>
        <div id="folded">
          <PinnedSection items={['a', 'b']} row={(x) => <div key={x}>{x}</div>} folded snoozed={snoozed(false, () => toggled++)} onToggle={() => folded++} />
        </div>
        <div id="searching">
          <PinnedSection items={['a']} row={(x) => <div key={x}>{x}</div>} snoozed={snoozed(true)} />
        </div>
        <div id="none">
          <PinnedSection items={['a']} row={(x) => <div key={x}>{x}</div>} />
        </div>
      </>,
    );
    try {
      const away = view.el.querySelector<HTMLButtonElement>('#away .ca-bay-action button.ca-linkbtn')!;
      // Every pin is counted, the sleeping one too, and the link says how many sleep.
      expect(view.el.querySelector('#away .ca-bay-count')?.textContent).toBe('3');
      expect(away.textContent).toBe('Show 1 snoozed');
      expect(away.getAttribute('aria-expanded')).toBe('false');
      expect(away.title).toContain('Kestrel pricing notes, until Tue 9 AM');
      act(() => away.click());
      expect([toggled, folded]).toEqual([1, 0]);
      // Clicking the heading's lead still folds it.
      act(() => view.el.querySelector<HTMLButtonElement>('#away .ca-bay-toggle')!.click());
      expect([toggled, folded]).toEqual([1, 1]);
      // Listed: the count is the rows', and the link says Hide snoozed with aria-expanded=true.
      const openBtn = view.el.querySelector<HTMLButtonElement>('#open .ca-bay-action button.ca-linkbtn')!;
      expect(openBtn.textContent).toBe('Hide snoozed');
      expect(openBtn.getAttribute('aria-expanded')).toBe('true');
      expect(view.el.querySelector('#open .ca-bay-count')?.textContent).toBe('3');
      // Folded: no link shown while the section itself is folded, count still includes sleeping pin.
      expect(view.el.querySelector('#folded .ca-bay-action')).toBeNull();
      expect(view.el.querySelector('#folded .ca-bay-count')?.textContent).toBe('3');
      // A search lists it anyway: a plain note says so, no toggle button.
      expect(view.el.querySelector('#searching .ca-bay-action button')).toBeNull();
      expect(view.el.querySelector<HTMLElement>('#searching .ca-bay-action span')?.textContent).toBe('1 snoozed');
      expect(view.el.querySelector<HTMLElement>('#searching .ca-bay-action span')?.title).toContain('listed while you search');
      // No snoozed pins, no snoozed link.
      expect(view.el.querySelector('#none .ca-bay-action')).toBeNull();
    } finally {
      view.unmount();
    }
  });
});

describe('PRs, Todo, and Schedules row cleanups', () => {
  it('hides diff on one-line PR rows and disposable worktrees on two-line PR rows', () => {
    const disposable = fx.lane({ project: 'Northwind', repo: 'sdk', callsign: 'random-slug', origin: 'script', reuse: undefined });
    const reusable = fx.lane({ project: 'Northwind', repo: 'sdk', callsign: 'kestrel', origin: 'script', reuse: 'review' });
    const row = (n: number, lane: ReturnType<typeof fx.lane>): PrRowItem => ({
      kind: 'pr',
      key: `northwind/sdk#${n}`,
      pr: fx.prItem({ number: n, repo: 'sdk', repoSlug: 'northwind/sdk', project: 'Northwind', additions: 40, deletions: 10 }),
      lane,
      sessions: [],
      places: [],
      primary: null,
    });
    const common = {
      pinned: [],
      sections: [{ id: 'mine' as const, label: 'Mine', rows: [row(1, disposable), row(2, reusable)] }],
      sort: 'status' as const,
      now: fx.NOW,
      selectedKey: null,
      picked: new Set<string>(),
      domId: (r: PrRowItem) => `row-${r.key}`,
      showDone: false,
      onToggleDone: () => {},
      onSelect: () => {},
      onOpen: () => {},
      onOpenSession: () => {},
      onContextMenu: () => {},
      onPlacePinned: () => {},
      onUnpin: () => {},
    };
    const view = mount(
      <>
        <div id="pr-one">
          <PrsView {...common} lines="one" />
        </div>
        <div id="pr-two">
          <PrsView {...common} lines="two" />
        </div>
      </>,
    );
    try {
      expect(view.el.querySelector('#pr-one .ca-diff')).toBeNull();
      expect(view.el.querySelector('#pr-two .ca-diff')).not.toBeNull();
      // Disposable worktree omitted on 2-line PR row; reusable slot kept.
      expect(view.el.querySelector('#pr-two [id="row-northwind/sdk#1"] .ca-wtchip')).toBeNull();
      expect(view.el.querySelector('#pr-two [id="row-northwind/sdk#2"] .ca-wtchip')?.textContent).toBe('kestrel');
    } finally {
      view.unmount();
    }
  });

  it('hides attachment counts on one-line Todo rows and renders schedule descriptions as quiet text', () => {
    const todo = fx.todo({ id: 't1', project: 'Atlas', title: 'Ship it', description: 'See [image](img.png) for details' });
    const todoView = mount(
      <TodoView
        sections={[{ id: 'ready', label: 'Ready', rows: [{ kind: 'todo', key: 't1', todo, labels: [], lane: null, attended: false, primary: null, sessions: [], places: [], lastActivity: fx.NOW }] }]}
        todos={[todo]}
        sort="status"
        lines="one"
        now={fx.NOW}
        selectedKey={null}
        picked={new Set()}
        domId={(r) => `row-${r.key}`}
        canReorder
        onSelect={() => {}}
        onOpen={() => {}}
        onContextMenu={() => {}}
        onOpenSession={() => {}}
        onShowPr={() => {}}
        onOpenPr={() => {}}
        onFilterLabel={() => {}}
        onMove={() => {}}
        showDone={false}
        onToggleDone={() => {}}
        showArchived={false}
        onToggleArchived={() => {}}
        composer={null}
        adding={false}
        empty={null}
      />,
    );
    const sched: ScheduleItem = { ...blankSchedule('/Users/me/projects/atlas'), id: 's1', name: 'Morning triage', whenWords: 'Weekdays at 9:00', runs: [], asked: 0 };
    const schedView = mount(
      <SchedulesView
        listing={{ sections: [{ id: 'active', rows: [sched] }, { id: 'oneOff', rows: [] }, { id: 'finished', rows: [] }], grouped: null }}
        groupActs={{ onSelect: () => {}, onOpen: () => {}, onOpenTarget: () => {}, onMenu: () => {}, onPrMenu: () => {}, onPrShow: () => {}, onPrOpen: () => {}, onToggle: () => {} }}
        sort="next"
        slim
        harnessItems={[]}
        now={fx.NOW}
        selectedId={null}
        sessionShown={false}
        sessionTitle={() => null}
        showFinished={false}
        onToggleFinished={() => {}}
        onSelect={() => {}}
        onEdit={() => {}}
        onMenu={() => {}}
        onOpenHarness={() => {}}
      />,
    );
    try {
      expect(todoView.el.querySelector('.ca-todorow-attached')).toBeNull();
      expect(schedView.el.querySelector('.ca-schedrow .ca-lane-detail')?.textContent).toBe('Weekdays at 9:00');
    } finally {
      todoView.unmount();
      schedView.unmount();
    }
  });

  it('collapses groups via chevron without selecting worktree headings, lists children in .ca-group-body, and hides repeated project under ProjectHead', () => {
    const lane = fx.lane({ id: '/r/web-wt', project: 'Northwind', repo: 'web', callsign: 'dusk' });
    const session = fx.session({ key: 'claude:a:g1', title: 'Grouped work' });
    const actions: string[] = [];
    const baseActs: GroupActs = {
      onSelect: () => void actions.push('select'),
      onOpen: () => {},
      onOpenTarget: () => {},
      onMenu: () => {},
      onPrMenu: () => {},
      onPrShow: () => {},
      onPrOpen: () => {},
      onToggle: () => {},
      onCollapse: (g) => void actions.push(`collapse:${g.fold}`),
    };
    const wtGroup = { key: lane.id, by: 'worktree' as const, lane, repo: null, project: null, rows: [session], all: [session], folded: 0, fold: `worktree/${lane.id}`, opened: false };
    const projGroup = { key: 'Northwind', by: 'project' as const, lane: null, repo: null, project: 'Northwind', rows: [session], all: [session], folded: 0, fold: 'project/Northwind', opened: false };
    const openView = mount(
      <>
        <div id="wt-open">
          <GroupBlock g={wtGroup} acts={{ ...baseActs, collapsed: () => false }} now={fx.NOW} rows none="No worktree">
            <AgentRow lane={lane} session={session} domId="row-g1" now={fx.NOW} slim selected={false} onSelect={() => {}} onOpen={() => {}} inWorktree />
          </GroupBlock>
        </div>
        <div id="wt-closed">
          <GroupBlock g={wtGroup} acts={{ ...baseActs, collapsed: () => true }} now={fx.NOW} rows none="No worktree">
            <AgentRow lane={lane} session={session} domId="row-g2" now={fx.NOW} slim selected={false} onSelect={() => {}} onOpen={() => {}} inWorktree />
          </GroupBlock>
        </div>
        <div id="proj-open">
          <GroupBlock g={projGroup} acts={{ ...baseActs, collapsed: () => false }} now={fx.NOW} rows={false} none="No project">
            <AgentRow lane={lane} session={session} domId="row-g3" now={fx.NOW} slim selected={false} onSelect={() => {}} onOpen={() => {}} />
          </GroupBlock>
        </div>
      </>,
    );
    try {
      // Open group renders .ca-group-body with its child; collapsed group hides it.
      expect(openView.el.querySelector('#wt-open .ca-group-body .ca-lane.is-agent')).not.toBeNull();
      expect(openView.el.querySelector('#wt-closed .ca-group-body')).toBeNull();
      expect(openView.el.querySelector('#wt-open .ca-grouphead-count')?.textContent).toBe('1');
      // Clicking the worktree heading's chevron collapses without firing onSelect.
      const toggle = openView.el.querySelector<HTMLButtonElement>('#wt-open .ca-grouphead-toggle');
      expect(toggle?.getAttribute('aria-expanded')).toBe('true');
      act(() => {
        toggle?.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
        toggle?.click();
      });
      expect(actions).toEqual([`collapse:worktree/${lane.id}`]);
      // ProjectHead names the project with no avatar, as every heading reads alike, and wraps
      // children in ProjectSaidHere, so a row has no column for the project again.
      const projHead = openView.el.querySelector('#proj-open .ca-grouphead.is-project-head');
      expect(projHead?.querySelector('.ca-grouphead-name')?.textContent).toBe('Northwind');
      expect(projHead?.querySelector('img.ca-projicon')).toBeNull();
      expect(openView.el.querySelector('#proj-open .ca-group-body .ca-rowend')).not.toBeNull();
      expect(openView.el.querySelector('#proj-open .ca-group-body .ca-rowend-place')).toBeNull();
      // Clicking a ProjectHead toggles collapse.
      act(() => {
        (projHead as HTMLElement)?.click();
      });
      expect(actions).toEqual([`collapse:worktree/${lane.id}`, 'collapse:project/Northwind']);
      const repoMain = fx.lane({ id: '/r/atlas', project: 'Atlas', repo: 'atlas', callsign: 'atlas', origin: 'main', reuse: 'open' });
      const repoSlot = fx.lane({ id: '/r/ci-landing', project: 'Atlas', repo: 'atlas', callsign: 'ci-landing', origin: 'claude-app', reuse: 'open' });
      const repoView = mount(
        <>
          <div id="repo-main">
            <AgentRow lane={repoMain} session={session} domId="row-rm" now={fx.NOW} slim selected={false} onSelect={() => {}} onOpen={() => {}} inRepo />
          </div>
          <div id="repo-slot">
            <AgentRow lane={repoSlot} session={session} domId="row-rs" now={fx.NOW} slim selected={false} onSelect={() => {}} onOpen={() => {}} inRepo />
          </div>
        </>,
      );
      try {
        expect(repoView.el.querySelector('#repo-main .ca-rowend-place')).toBeNull();
        expect(repoView.el.querySelector('#repo-slot .ca-rowend-place')).toBeNull();
      } finally {
        repoView.unmount();
      }
    } finally {
      openView.unmount();
    }
  });
});

describe('Another device on a row', () => {
  it('says the device outside the chips and the branch, which give way when the row is short of room', () => {
    const device = { name: 'Studio Mac', short: 'Studio', color: 'teal', online: true, lastSeen: null };
    const lane = fx.lane({ id: '/r/away', project: 'Atlas', repo: 'atlas', callsign: 'kestrel', origin: 'script', reuse: 'open', device });
    const session = fx.session({ key: 'claude:a:dev', title: 'On the other Mac' });
    const group = { key: lane.id, by: 'worktree' as const, lane, repo: null, project: null, rows: [session], all: [session], folded: 0, fold: `worktree/${lane.id}`, opened: false };
    const acts: GroupActs = { onSelect: () => {}, onOpen: () => {}, onOpenTarget: () => {}, onMenu: () => {}, onPrMenu: () => {}, onPrShow: () => {}, onPrOpen: () => {}, onToggle: () => {}, onCollapse: () => {}, collapsed: () => true };
    const view = mount(
      <>
        <div id="slim">
          <AgentRow lane={lane} session={session} domId="row-d1" now={fx.NOW} slim selected={false} onSelect={() => {}} onOpen={() => {}} />
        </div>
        <div id="two">
          <AgentRow lane={lane} session={session} domId="row-d2" now={fx.NOW} selected={false} onSelect={() => {}} onOpen={() => {}} />
        </div>
        <div id="head">
          <GroupBlock g={group} acts={acts} now={fx.NOW} rows none="No worktree">
            {null}
          </GroupBlock>
        </div>
      </>,
    );
    try {
      // One line leaves it to the panel and the card of where it is.
      expect(view.el.querySelector('#slim .ca-devbadge')).toBeNull();
      expect(view.el.querySelector('#slim .ca-rowend-place')?.getAttribute('aria-label')).toBe('Atlas');
      for (const id of ['two', 'head']) {
        const badges = [...view.el.querySelectorAll(`#${id} .ca-devbadge`)];
        expect(badges, id).toHaveLength(1);
        expect(badges[0].closest('.ca-chips, .ca-lane-sub'), id).toBeNull();
        // Said once: the worktree's chip leaves it to the badge.
        expect(view.el.querySelector(`#${id} .ca-wtchip-device`), id).toBeNull();
      }
    } finally {
      view.unmount();
    }
  });

  it('shows its helpers’ open PRs on a main bot’s or session’s row, one icon with how many, and none on a nested helper’s', () => {
    const mainLane = fx.lane({ id: '/r/main', callsign: 'main', branch: 'main', pr: null });
    const bot = fx.session({ key: 'claude:a:bot', title: 'Spotbot' });
    const helper = fx.session({ key: 'claude:a:h1', title: 'Fix triage' });
    const pr1 = fx.pr({ number: 544, title: 'Fix timeout', url: 'https://github.com/o/r/pull/544', state: 'open' });
    const pr2 = fx.pr({ number: 547, title: 'Cap activity', url: 'https://github.com/o/r/pull/547', state: 'approved' });
    const shown: number[] = [];
    const view = mount(
      <>
        <div id="one">
          <AgentRow lane={mainLane} session={bot} domId="row-p1" now={fx.NOW} slim selected={false} onSelect={() => {}} onOpen={() => {}} prs={[pr1]} onPrShow={(p) => shown.push(p.number)} />
        </div>
        <div id="many">
          <AgentRow lane={mainLane} session={bot} domId="row-p2" now={fx.NOW} slim selected={false} onSelect={() => {}} onOpen={() => {}} prs={[pr1, pr2]} onPrShow={(p) => shown.push(p.number)} />
        </div>
        <div id="nested">
          <AgentRow lane={fx.lane({ id: '/r/h', pr: pr1 })} session={helper} domId="row-p3" now={fx.NOW} slim nested selected={false} onSelect={() => {}} onOpen={() => {}} prs={[pr1]} />
        </div>
      </>,
    );
    try {
      const icon = (id: string) => view.el.querySelector(`#${id} .ca-rowend-pr`)!;
      expect(icon('one').getAttribute('aria-label')).toContain('#544');
      expect(icon('one').querySelector('.ca-rowend-count')).toBeNull();
      expect(icon('many').querySelector('.ca-rowend-count')?.textContent).toBe('2');
      expect(icon('nested').childElementCount).toBe(0);
    } finally {
      view.unmount();
    }
  });
});

describe('SchedulesView orchestrator display and search parity', () => {
  it('renders stored orchestrator names directly so searching by the displayed row title always matches', () => {
    const atlasBare: ScheduleItem = {
      ...blankSchedule(''),
      id: 'o-atlas',
      name: 'Orchestrator',
      orchestrates: { project: 'Atlas' },
      whenWords: 'When something in Atlas needs a look',
      runs: [],
      asked: 0,
    };
    const northwind: ScheduleItem = {
      ...blankSchedule(''),
      id: 'o-nw',
      name: 'Northwind orchestrator',
      orchestrates: { project: 'Northwind' },
      whenWords: 'When something in Northwind needs a look',
      runs: [],
      asked: 0,
    };
    const devops: ScheduleItem = {
      ...blankSchedule(''),
      id: 'o-ops',
      name: 'Devops watch',
      orchestrates: { project: 'Ops' },
      whenWords: 'When something in Ops needs a look',
      runs: [],
      asked: 0,
    };
    const items = [atlasBare, northwind, devops];
    const view = mount(
      <SchedulesView
        listing={{ sections: [{ id: 'active', rows: items }, { id: 'oneOff', rows: [] }, { id: 'finished', rows: [] }], grouped: null }}
        groupActs={{ onSelect: () => {}, onOpen: () => {}, onOpenTarget: () => {}, onMenu: () => {}, onPrMenu: () => {}, onPrShow: () => {}, onPrOpen: () => {}, onToggle: () => {} }}
        sort="next"
        slim
        harnessItems={[]}
        now={fx.NOW}
        selectedId={null}
        sessionShown={false}
        sessionTitle={() => null}
        showFinished={false}
        onToggleFinished={() => {}}
        onSelect={() => {}}
        onEdit={() => {}}
        onMenu={() => {}}
        onOpenHarness={() => {}}
      />,
    );
    try {
      const row = (id: string) => view.el.querySelector<HTMLElement>(`#schedule-${id}`);
      const shown = (id: string) => row(id)?.querySelector('.ca-schedrow-name')?.textContent ?? '';
      expect(shown('o-atlas')).toBe('Orchestrator');
      expect(shown('o-nw')).toBe('Northwind orchestrator');
      expect(shown('o-ops')).toBe('Devops watch');
      // Accessible labels omit scope only on the exact generated `<Project> orchestrator` title.
      expect(row('o-atlas')?.getAttribute('aria-label')).toBe('Orchestrator, for Atlas');
      expect(row('o-nw')?.getAttribute('aria-label')).toBe('Northwind orchestrator');
      expect(row('o-ops')?.getAttribute('aria-label')).toBe('Devops watch, for Ops');
      // Searching Schedules by the exact rendered row title finds each orchestrator.
      expect(schedulesIn(items, [], [], 'Atlas', shown('o-atlas')).map((x) => x.id)).toEqual(['o-atlas']);
      expect(schedulesIn(items, [], [], ALL_PROJECTS, shown('o-nw')).map((x) => x.id)).toEqual(['o-nw']);
      expect(schedulesIn(items, [], [], 'Ops', shown('o-ops')).map((x) => x.id)).toEqual(['o-ops']);
    } finally {
      view.unmount();
    }
  });
});
