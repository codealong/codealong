// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import type { ReactNode } from 'react';
import { sessionHomes } from '../lanes';
import { blankSchedule } from '../schedules';
import * as fx from '../testing/fixtures';
import type { BotItem, HarnessSchedule, ScheduleItem } from '../types';
import type { PlaceActs } from './PanelSession';
import { HarnessSchedulePanel, SchedulePanel, UnreadSchedulePanel } from './SchedulePanel';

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

function panel(over: { item?: ScheduleItem; places?: Partial<PlaceActs>; botOf?: (id: string) => BotItem | undefined } = {}) {
  const places: PlaceActs = { onShowLane: vi.fn(), onLaneMenu: vi.fn(), onShowSession: vi.fn(), onOpenSession: vi.fn(), onSessionMenu: vi.fn(), ...over.places };
  const props = { item: over.item ?? item, now: fx.NOW, homes, places, botOf: over.botOf, onShowSession: vi.fn(), onRun: vi.fn(), onPause: vi.fn(), onEdit: vi.fn(), onMenu: vi.fn(), onAnswer: vi.fn(() => Promise.resolve()) };
  return { node: <SchedulePanel {...props} />, places, onAnswer: props.onAnswer };
}

describe('a schedule’s panel lists the sessions its runs started, as a PR’s or a todo’s does', () => {
  it('a line each under its header: the latest run’s and what it started, the rest a click away', () => {
    const { node, places } = panel();
    const { el } = render(node);
    const lines = () => [...el.querySelectorAll('header .ca-psline')];
    const titles = () => lines().map((l) => l.querySelector('.ca-sessinsp-kin-title')?.textContent);
    expect(titles()).toEqual(['Morning triage', 'Fix the flaky check']);
    // What the run's session started hangs from it.
    expect(lines().map((l) => !!l.querySelector('.ca-sessinsp-elbow'))).toEqual([false, true]);
    // The header says the worktree it runs in, a line its own where that's another.
    expect(el.querySelector('.ca-schedinsp-meta .ca-sessinsp-lane')?.textContent).toBe('atlas');
    expect(lines().map((l) => l.querySelector('.ca-sessinsp-lane')?.textContent)).toEqual([undefined, 'kestrel']);
    // A click on one shows it, as the window says (its schedule's panel's place, in Schedules).
    vi.useFakeTimers();
    try {
      click(lines()[1].querySelector('.ca-sessinsp-kin'));
      act(() => void vi.runAllTimers());
    } finally {
      vi.useRealTimers();
    }
    expect(places.onShowSession).toHaveBeenCalledWith(kestrel, handed);
    click(button(el, /Show 1 finished/));
    expect(titles()).toEqual(['Morning triage', 'Fix the flaky check', 'Yesterday’s triage']);
  });

  it('says the worktree the engine found for a folder written from your home', () => {
    const shared: ScheduleItem = { ...item, run: { ...item.run, folder: '~/w/atlas' }, worktree: atlas.id };
    const { el } = render(panel({ item: shared }).node);
    expect(el.querySelector('.ca-schedinsp-meta .ca-sessinsp-lane')?.textContent).toBe('atlas');
    expect(el.querySelector('header .ca-psline .ca-sessinsp-lane')?.textContent).toBe('kestrel');
  });

  it('says nothing of sessions for one whose runs started none', () => {
    const { el } = render(panel({ item: { ...item, runs: [] } }).node);
    expect(el.querySelector('.ca-pslines')).toBeNull();
  });
});

describe('a schedule’s runs', () => {
  it('times in a row skipped for the same reason are one line, open as the next joins it', () => {
    const minute = 60_000;
    const skipped = (times: number) => ({ at: fx.NOW - (12 - times) * 5 * minute, since: fx.NOW - 60 * minute, times, due: fx.NOW, outcome: 'skipped' as const, why: `9:0${times}`, said: 'Its check printed nothing.' });
    const withRuns = (times: number) => panel({ item: { ...item, runs: [skipped(times), run(latest.key, fx.NOW - 86_400_000)] } }).node;
    const { el, rerender } = render(withRuns(8));
    const lines = () => [...el.querySelectorAll('.ca-schedlog-run')];
    expect(lines()).toHaveLength(2);
    expect(lines()[0].querySelector('.ca-schedlog-what')?.textContent).toMatch(/^Skipped8 times since \d+:\d\dIts check printed nothing\.$/);
    click(lines()[0].querySelector('.ca-schedlog-line'));
    expect(lines()[0].querySelector('.ca-schedlog-detail')?.textContent).toMatch(/the latest of 8 since /);
    rerender(withRuns(9));
    expect(lines()).toHaveLength(2);
    expect(lines()[0].querySelector('.ca-schedlog-detail')?.textContent).toMatch(/the latest of 9 since /);
  });
});

// What an agent gave it to run (the engine's schedules/asks.rs): its panel can answer, as the
// session that asked may be gone.
describe('a schedule’s panel asks you about the shell commands an agent gave it', () => {
  const commandAsk = { id: 'schedule-ask-1', session: latest.key, at: fx.NOW };
  const waits: ScheduleItem = {
    ...item,
    when: { kind: 'watch', command: './deploys --since', every: '5m', mode: 'lines' },
    onlyIf: 'test -f ready',
    commandAsk,
    asks: { id: item.id, name: 'Triage', when: 'Looks every 5m for something new', cwd: '~/w/atlas', commands: [{ says: 'Watch', command: './deploys --since' }, { says: 'Check before each run', command: 'test -f ready' }] },
  };
  const askOf = (el: Element) => el.querySelector('.ca-schedask');

  it('shows each whole, once, with Allow and Deny, and no switch or Run now meanwhile', async () => {
    const { node, onAnswer } = panel({ item: waits });
    const { el } = render(node);
    const ask = askOf(el)!;
    expect([...ask.querySelectorAll('.ca-schedask-commands > div')].map((d) => [d.querySelector('.ca-label')?.textContent, d.querySelector('.ca-approval-input')?.textContent])).toEqual([
      ['Watch', './deploys --since'],
      ['Check before each run', 'test -f ready'],
    ]);
    expect(ask.textContent).toContain('In ~/w/atlas, as you, outside any sandbox');
    expect(el.textContent!.split('./deploys --since')).toHaveLength(2);
    expect(el.querySelector('[role="switch"]')).toBeNull();
    expect(el.textContent).toContain('Waits for your OK');
    expect((button(el, /^Run now/) as HTMLButtonElement).disabled).toBe(true);
    click(button(ask, /^Deny/));
    await settle();
    click(button(ask, /^Allow/));
    await settle();
    expect(onAnswer.mock.calls).toEqual([[false], [true]]);
  });

  it('says it runs on your other machines too, where it does', () => {
    const { el } = render(panel({ item: { ...waits, asks: { ...waits.asks!, machines: 'on each of your machines' } } }).node);
    expect(askOf(el)!.textContent).toContain('In ~/w/atlas on each of your machines, as you, outside any sandbox');
  });

  it('can still allow one you didn’t', () => {
    const { el } = render(panel({ item: { ...waits, commandAsk: { ...commandAsk, deniedAt: fx.NOW } } }).node);
    const ask = askOf(el)!;
    expect(ask.textContent).toContain('You didn’t allow these shell commands, so it doesn’t run.');
    expect([...ask.querySelectorAll('.ca-schedask-foot button')].map((b) => b.textContent)).toEqual(['Allow']);
    expect(askOf(render(panel().node).el)).toBeNull();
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

  it('marks its panel head by what it wakes: bot face or robot icon, target session emblem, terminal for scripts', () => {
    const stale = { emoji: '🔥', name: 'stale' };
    const botFace = { emoji: '🛡️', name: 'Specsec' };
    const botOf = (id: string) =>
      id === 'b-sec'
        ? ({ id: 'b-sec', name: 'Specsec', face: botFace } as unknown as BotItem)
        : id === 'b-plain'
          ? ({ id: 'b-plain', name: 'Plain' } as unknown as BotItem)
          : undefined;
    const { el: botEl } = render(panel({ item: { ...item, run: { ...item.run, to: 'bot', bot: 'b-sec' }, emblem: stale }, botOf }).node);
    expect(botEl.querySelector('.ca-panelhead-mark .ca-emblem')?.textContent).toBe('🛡️');

    const { el: plainEl } = render(panel({ item: { ...item, run: { ...item.run, to: 'bot', bot: 'b-plain' }, emblem: stale }, botOf }).node);
    expect(plainEl.querySelector('.ca-panelhead-mark .ca-emblem')).toBeNull();
    expect(plainEl.querySelector('.ca-panelhead-mark svg')?.getAttribute('aria-label')).toBe('Wakes Plain');

    const { el: cmdEl } = render(panel({ item: { ...item, run: { ...item.run, to: 'command', command: 'echo hi' }, emblem: stale } }).node);
    expect(cmdEl.querySelector('.ca-panelhead-mark .ca-emblem')).toBeNull();
    expect(cmdEl.querySelector('.ca-panelhead-mark svg')?.getAttribute('aria-label')).toBe('Runs a shell command');

    const parrot = fx.session({ key: 'claude:claude:parrot', title: 'Parrot', emblem: { emoji: '🦜', name: 'parrot' } });
    // Archived original still hydrated in homes with a different emblem while s.emblem holds the moved copy's.
    const movedOrig = fx.session({ key: 'claude:claude:old', title: 'Old', archived: true, emblem: { emoji: '🐢', name: 'turtle' } });
    const parrotHomes = sessionHomes([fx.lane({ id: '/w/atlas', callsign: 'atlas', project: 'Atlas', sessions: [parrot, movedOrig] })]);
    const places: PlaceActs = { onShowLane: vi.fn(), onLaneMenu: vi.fn(), onShowSession: vi.fn(), onOpenSession: vi.fn(), onSessionMenu: vi.fn() };
    const { el: sessEl } = render(
      <SchedulePanel item={{ ...item, run: { ...item.run, to: 'session', session: parrot.key }, emblem: parrot.emblem }} now={fx.NOW} homes={parrotHomes} places={places} onShowSession={vi.fn()} onRun={vi.fn()} onPause={vi.fn()} onEdit={vi.fn()} onMenu={vi.fn()} onAnswer={vi.fn()} />,
    );
    expect(sessEl.querySelector('.ca-panelhead-mark .ca-emblem')?.textContent).toBe('🦜');

    const { el: movedEl } = render(
      <SchedulePanel item={{ ...item, run: { ...item.run, to: 'session', session: movedOrig.key }, thread: parrot.key, emblem: { emoji: '🦅', name: 'eagle' } }} now={fx.NOW} homes={parrotHomes} places={places} onShowSession={vi.fn()} onRun={vi.fn()} onPause={vi.fn()} onEdit={vi.fn()} onMenu={vi.fn()} onAnswer={vi.fn()} />,
    );
    expect(movedEl.querySelector('.ca-panelhead-mark .ca-emblem')?.textContent).toBe('🦅');
    // Moved `To::Session` shows one "Sends to" button pointing at the resolved copy, and explains Done/Archived waking.
    const kins = [...movedEl.querySelectorAll('.ca-insp-sec .ca-sessinsp-kin')];
    expect(kins).toHaveLength(1);
    expect(kins[0].textContent).toContain('Sends to');
    expect(kins[0].textContent).toContain('Parrot');
    expect(movedEl.textContent).toContain('If it’s Done or Archived, the run wakes it and brings it back to Your turn.');

    const harness: HarnessSchedule = { id: 'loop-1', key: 'claude:loop:1', harness: 'claude', account: 'claude', kind: 'Cron job', name: 'Loop', prompt: 'Check', whenWords: 'Every 15m', paused: false, session: parrot.key, lasts: '' };
    const { el: harnessEl } = render(<HarnessSchedulePanel item={harness} now={fx.NOW} sessionOf={(k) => parrotHomes.get(k) ?? null} onShowSession={vi.fn()} onOpen={vi.fn()} />);
    expect(harnessEl.querySelector('.ca-panelhead-mark .ca-emblem')?.textContent).toBe('🦜');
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
