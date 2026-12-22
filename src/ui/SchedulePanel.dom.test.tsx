// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import type { ReactNode } from 'react';
import { sessionHomes } from '../lanes';
import { blankSchedule } from '../schedules';
import * as fx from '../testing/fixtures';
import type { ScheduleItem } from '../types';
import type { PlaceActs } from './PanelSession';
import { SchedulePanel, UnreadSchedulePanel } from './SchedulePanel';

// The strip over the panel measures itself with ResizeObserver, which jsdom omits.
if (typeof globalThis.ResizeObserver === 'undefined') {
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}

function render(node: ReactNode) {
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(node));
  return { el, rerender: (next: ReactNode) => act(() => root.render(next)), unmount: () => act(() => root.unmount()) };
}

const click = (el: Element | null | undefined) => act(() => el?.dispatchEvent(new MouseEvent('click', { bubbles: true })));
const button = (el: Element, words: RegExp) => [...el.querySelectorAll('button')].find((b) => words.test(b.textContent ?? '') || words.test(b.getAttribute('aria-label') ?? ''));

// Its latest run started a session in atlas, which started one in kestrel; an earlier run's
// session is in atlas too.
const latest = fx.session({ key: 'claude:claude:latest', title: 'Morning triage', lastActivity: fx.NOW - 60_000 });
const handed = fx.session({ key: 'claude:claude:handed', title: 'Fix the flaky check', origin: { key: latest.key, how: 'started' } });
const earlier = fx.session({ key: 'claude:claude:earlier', title: 'Yesterday’s triage', lastActivity: fx.NOW - 86_400_000 });
const atlas = fx.lane({ id: '/w/atlas', callsign: 'atlas', project: 'Atlas', sessions: [latest, earlier] });
const kestrel = fx.lane({ id: '/w/kestrel', callsign: 'kestrel', project: 'Atlas', sessions: [handed] });
const homes = sessionHomes([atlas, kestrel]);
const run = (session: string, at: number) => ({ at, outcome: 'started' as const, why: 'Its time came', said: '', session, byHand: false });
const item: ScheduleItem = { ...blankSchedule('/w/atlas'), id: 's-triage', name: 'Triage', whenWords: 'Weekdays at 9:00', runs: [run(latest.key, fx.NOW - 60_000), run(earlier.key, fx.NOW - 86_400_000)], asked: 0 };

function panel(over: { item?: ScheduleItem; places?: Partial<PlaceActs> } = {}) {
  const places: PlaceActs = { onShowLane: vi.fn(), onLaneMenu: vi.fn(), onShowSession: vi.fn(), onOpenSession: vi.fn(), onSessionMenu: vi.fn(), ...over.places };
  const props = { item: over.item ?? item, now: fx.NOW, homes, places, onShowSession: vi.fn(), onRun: vi.fn(), onPause: vi.fn(), onEdit: vi.fn(), onMenu: vi.fn() };
  return { node: <SchedulePanel {...props} />, places };
}

describe('a schedule’s panel lists the sessions its runs started, as a PR’s or a todo’s does', () => {
  it('as chips under its header: the latest run’s and what it started, the rest a click away', () => {
    window.localStorage.clear();
    const { node, places } = panel();
    const { el } = render(node);
    const chips = el.querySelector('header .ca-schedinsp-sessions');
    expect(chips?.textContent).toContain('Morning triage');
    expect(chips?.textContent).toContain('Fix the flaky check');
    expect(chips?.textContent).not.toContain('Yesterday’s triage');
    click(button(el, /List 1 more session/));
    expect(el.querySelector('header .ca-schedinsp-sessions')?.textContent).toContain('Yesterday’s triage');
    // A click on one shows it, as the window says (its schedule's panel's place, in Schedules).
    click([...el.querySelectorAll('header .ca-chip')].find((c) => c.textContent?.includes('Fix the flaky check')));
    expect(places.onShowSession).toHaveBeenCalledWith(kestrel, handed);
  });

  it('under their worktrees with its details open, as you left them for every schedule', () => {
    window.localStorage.clear();
    const { el } = render(panel().node);
    click(button(el, /Details/));
    expect(el.querySelector('header .ca-schedinsp-sessions')).toBeNull();
    const tree = el.querySelector('[role="tree"][aria-label="Its sessions"]');
    expect([...(tree?.querySelectorAll('.ca-nav-label') ?? [])].map((n) => n.textContent)).toEqual(['atlas', 'kestrel']);
    expect(tree?.textContent).toContain('Morning triage');
    // Another schedule's panel opens with its details open too.
    const other = render(panel({ item: { ...item, id: 's-other' } }).node);
    expect(other.el.querySelector('[role="tree"][aria-label="Its sessions"]')).not.toBeNull();
  });

  it('says nothing of sessions for one whose runs started none', () => {
    window.localStorage.clear();
    const { el } = render(panel({ item: { ...item, runs: [] } }).node);
    expect(el.querySelector('.ca-schedinsp-sessions')).toBeNull();
    expect(button(el, /Details/)).toBeUndefined();
  });
});

describe('a schedule’s panel says what it does as its kind has it', () => {
  it('on spare usage: no times to miss, and the next run waits for the last rather than skipping', () => {
    window.localStorage.clear();
    const spare: ScheduleItem = { ...item, when: { kind: 'spare', left: 30, before: '8h' }, whenWords: 'When its account has 30% left, up to 8h before it resets' };
    const { el } = render(panel({ item: spare }).node);
    expect(el.textContent).toContain('While the last run still works or waits on you, the next waits for it.');
    expect(el.textContent).not.toContain('Skips a run');
    expect(el.textContent).not.toContain('A time missed');
    // Other kinds say as they did.
    const { el: timed } = render(panel().node);
    expect(timed.textContent).toContain('Skips a run while the last one still works or waits on you.');
    expect(timed.textContent).toContain('A time missed while the machine slept');
  });
});

// One in schedules.json this version can't read (schedules/unread.rs): why, that it's kept and not
// run, and deleting it, the one change made to it, which takes an id that reads.
describe('the panel of a schedule this version can’t read', () => {
  const later = { entry: 2, id: 's-2', name: 'Later', why: 'It’s a kind this version doesn’t know (someday).', bot: 'b-1' };
  const inDialog = (label: string) => [...document.querySelectorAll('[role="dialog"] button, dialog button')].find((b) => b.textContent?.trim() === label);
  it('says why it doesn’t run and what it wakes, and deletes it only once told', async () => {
    engine.answer('schedule_op', () => null);
    const onDeleted = vi.fn();
    const { el, unmount } = render(<UnreadSchedulePanel item={later} botName={(id) => (id === 'b-1' ? 'Triage bot' : null)} onDeleted={onDeleted} />);
    expect(el.querySelector('.ca-schedinsp-name')?.textContent).toBe('Later');
    expect(el.querySelector('[role="alert"]')?.textContent).toBe(later.why);
    expect(el.textContent).toContain('It wakes Triage bot.');
    expect(el.textContent).toContain('A version that reads it runs it again.');
    // Delete alone asks, with Cancel under the cursor; Cancel deletes nothing.
    click(button(el, /^Delete/));
    expect(document.body.textContent).toContain('Delete “Later”?');
    expect(document.body.textContent).toContain('it can’t make it again');
    expect(document.activeElement).toBe(inDialog('Cancel'));
    click(inDialog('Cancel'));
    await settle();
    expect(inDialog('Delete')).toBeUndefined();
    expect(engine.sent('schedule_op')).toEqual([]);
    // Said so, it's deleted.
    click(button(el, /^Delete/));
    act(() => (inDialog('Delete') as HTMLButtonElement).click());
    await settle();
    expect(engine.sent('schedule_op')).toEqual([{ op: { op: 'remove-unread', id: 's-2' } }]);
    expect(onDeleted).toHaveBeenCalledWith('Deleted “Later”.');
    expect(inDialog('Delete')).toBeUndefined();
    unmount();
  });
  it('stays asking, with why, when it isn’t deleted', async () => {
    engine.answer('schedule_op', () => {
      throw new Error('schedules.json is locked.');
    });
    const onDeleted = vi.fn();
    const { el, unmount } = render(<UnreadSchedulePanel item={later} onDeleted={onDeleted} />);
    click(button(el, /^Delete/));
    act(() => (inDialog('Delete') as HTMLButtonElement).click());
    await settle();
    expect(document.body.textContent).toContain('schedules.json is locked.');
    expect(onDeleted).not.toHaveBeenCalled();
    unmount();
  });
  it('with no id that reads, says it’s deleted by editing the file', () => {
    const { el, unmount } = render(<UnreadSchedulePanel item={{ entry: 5, why: 'It doesn’t read: invalid type.' }} onDeleted={vi.fn()} />);
    expect(el.querySelector('.ca-schedinsp-name')?.textContent).toBe('Entry 5 of schedules.json');
    expect(el.textContent).toContain('where it’s entry 5');
    click(button(el, /^Delete/));
    expect(inDialog('Delete')).toBeUndefined();
    unmount();
  });
});
