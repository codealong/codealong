// @vitest-environment jsdom
import { mountHook } from '../testing/dom';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { blankSchedule, scheduleListing } from '../schedules';
import * as fx from '../testing/fixtures';
import type { BotItem, HarnessSchedule, ScheduleItem, Session, UnreadSchedule } from '../types';
import { SchedulesView, useSelectedSectionOpen } from './SchedulesView';

const NOW = Date.UTC(2026, 9, 20, 12, 0);
let cleanup: (() => void) | null = null;
afterEach(() => {
  cleanup?.();
  cleanup = null;
});

const item = (over: Partial<ScheduleItem>): ScheduleItem => ({ ...blankSchedule('/Users/me/projects/northwind-app'), id: 's-1', name: 'Triage', whenWords: 'Weekdays at 9:00', runs: [], asked: 0, nextAt: NOW + 3_600_000, ...over });

function mount(
  items: ScheduleItem[],
  {
    slim = true,
    folded = [] as string[],
    by = 'none' as 'none' | 'flat',
    unread = [] as UnreadSchedule[],
    harnessItems = [] as HarnessSchedule[],
    botOf,
    sessionOf,
    onSelect = (_id: string) => {},
  }: {
    slim?: boolean;
    folded?: string[];
    by?: 'none' | 'flat';
    unread?: UnreadSchedule[];
    harnessItems?: HarnessSchedule[];
    botOf?: (id: string) => BotItem | undefined;
    sessionOf?: (key: string) => { session: Session } | null;
    onSelect?: (id: string) => void;
  } = {},
) {
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  const none = () => {};
  act(() =>
    root.render(
      <SchedulesView
        listing={scheduleListing(items, 'next', { by, lanes: [], opened: new Set(), whole: false })}
        groupActs={{ onSelect: none, onOpen: none, onOpenTarget: none, onMenu: none, onPrMenu: none, onPrShow: none, onPrOpen: none, onToggle: none, sectionFolded: (id) => folded.includes(id), onFoldSection: none, onOpenSection: none }}
        sort="next"
        slim={slim}
        harnessItems={harnessItems}
        unreadItems={unread}
        now={NOW}
        selectedId={null}
        sessionShown={false}
        sessionTitle={() => null}
        sessionOf={sessionOf}
        botOf={botOf}
        showFinished={false}
        onToggleFinished={none}
        onSelect={onSelect}
        onEdit={none}
        onMenu={none}
        onOpenHarness={none}
      />,
    ),
  );
  cleanup = () => {
    act(() => root.unmount());
    host.remove();
  };
  return host;
}

const headingOf = (row: Element) => row.closest('.ca-bayblock')?.querySelector('[role="heading"]')?.textContent ?? null;

// Every schedule is under a section's heading, as every todo and PR is (asked 2026-12-21): the
// ones that go on running under Repeating, which folds as the others do.
describe('SchedulesView sections', () => {
  it('lists the ones that go on running under Repeating, with the one-offs and paused under theirs', () => {
    const host = mount([item({ id: 's-run', name: 'Triage' }), item({ id: 's-once', name: 'Once', once: true }), item({ id: 's-off', name: 'Off', paused: true })]);
    const rows = [...host.querySelectorAll('.ca-schedrow')];
    expect(rows.map((r) => [r.querySelector('.ca-schedrow-name')?.textContent, headingOf(r)?.replace(/\d+.*$/, '')])).toEqual([
      ['Triage', 'Repeating'],
      ['Once', 'One-off'],
      ['Off', 'Paused'],
    ]);
  });

  it('with no groups, lists every one that isn’t finished under no heading, which a fold of Repeating doesn’t hide', () => {
    const host = mount([item({ id: 's-run', name: 'Triage' }), item({ id: 's-off', name: 'Off', paused: true })], { by: 'flat', folded: ['active', 'paused'] });
    const rows = [...host.querySelectorAll('.ca-schedrow')];
    expect(rows.map((r) => [r.querySelector('.ca-schedrow-name')?.textContent, headingOf(r)])).toEqual([
      ['Triage', null],
      ['Off', null],
    ]);
  });

  // One in schedules.json this version can't read (schedules/unread.rs) doesn't run: listed first,
  // under a heading nothing folds, with why and that it doesn't run.
  it('lists the ones this version can’t read first, under Not run by this version', () => {
    const picked: string[] = [];
    const unread = [{ entry: 2, id: 's-2', name: 'Later', why: 'It’s a kind this version doesn’t know (someday).' }];
    const host = mount([item({ id: 's-run', name: 'Triage' })], { slim: false, folded: ['active', 'unread'], unread, onSelect: (id) => picked.push(id) });
    const rows = [...host.querySelectorAll('.ca-schedrow')];
    expect(rows.map((r) => [r.querySelector('.ca-schedrow-name')?.textContent, headingOf(r)?.replace(/\d+.*$/, '')])).toEqual([['Later', 'Not run by this version']]);
    expect(rows[0].textContent).toContain('It’s a kind this version doesn’t know (someday).');
    expect(rows[0].querySelector('.ca-schedrow-next')?.textContent).toBe('Not run');
    act(() => rows[0].dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 })));
    expect(picked).toEqual(['unread:s-2']);
  });

  it('marks one whose shell commands wait for you, and lists one you didn’t allow with the paused', () => {
    const commandAsk = { id: 'schedule-ask-1', session: 'claude:claude:a', at: NOW };
    for (const slim of [true, false]) {
      const host = mount([item({ id: 's-waits', name: 'Waits', nextAt: undefined, commandAsk }), item({ id: 's-no', name: 'No', nextAt: undefined, commandAsk: { ...commandAsk, deniedAt: NOW } })], { slim });
      const rows = [...host.querySelectorAll('.ca-schedrow')];
      expect(rows.map((r) => [headingOf(r)?.replace(/\d+.*$/, ''), r.querySelector('.ca-chip')?.textContent, r.classList.contains('is-paused')])).toEqual([
        ['Repeating', 'Waits for your OK', false],
        ['Paused', 'Not allowed', true],
      ]);
      cleanup?.();
      cleanup = null;
    }
  });

  it('folds Repeating away under its heading', () => {
    const host = mount([item({ id: 's-run' })], { folded: ['active'] });
    expect(host.querySelector('.ca-schedrow')).toBeNull();
    expect(host.querySelector('[role="heading"]')?.textContent).toMatch(/^Repeating1/);
  });
});

// On one line a row reads as a todo's does: its name, then when it runs and what it does as one
// quiet run of words that gives way first, and its chips and next run at the line's end.
describe('a schedule on one line', () => {
  it('says when it runs after its name, then how far off its next run is, and leaves what it does to its panel', () => {
    const host = mount([item({ id: 's-run' })]);
    const line = host.querySelector('.ca-schedrow .ca-lane-line1')!;
    const parts = [...line.children].map((el) => el.className.split(' ').find((c) => c.startsWith('ca-')));
    expect(parts).toEqual(['ca-lane-headline', 'ca-lane-detail', 'ca-rowend']);
    const detail = line.querySelector('.ca-lane-detail')!;
    expect(detail.textContent).toBe('Weekdays at 9:00');
    expect(detail.getAttribute('title')).toMatch(/New session in /);
    expect(line.querySelector('.ca-schedrow-next')?.textContent).toBe('in 1h');
  });

  it('keeps what it does for the second line on two', () => {
    const host = mount([item({ id: 's-run' })], { slim: false });
    expect(host.querySelector('.ca-lane-line1 .ca-lane-detail')?.textContent).toBe('Weekdays at 9:00');
    expect(host.querySelector('.ca-lane-line2 .ca-schedrow-does')?.textContent).toMatch(/^New session in /);
  });

  it('marks each schedule by what it wakes: bot face or robot icon, target session emblem, terminal for scripts', () => {
    const secBot = { id: 'b-sec', name: 'Specsec', face: { emoji: '🛡️', name: 'Specsec' } } as unknown as BotItem;
    const plainBot = { id: 'b-plain', name: 'Plain' } as unknown as BotItem;
    const targetSess = fx.session({ key: 'claude:claude:t1', emblem: { emoji: '🦜', name: 'parrot' } });
    // Archived original still hydrated by key with a different emblem while s.emblem holds the moved copy's.
    const movedOrig = fx.session({ key: 'claude:claude:old', archived: true, emblem: { emoji: '🐢', name: 'turtle' } });
    const bareSess = fx.session({ key: 'claude:claude:t2' });
    const botOf = (id: string) => [secBot, plainBot].find((b) => b.id === id);
    const sessionOf = (key: string) => {
      const s = [targetSess, movedOrig, bareSess].find((x) => x.key === key);
      return s ? { session: s } : null;
    };
    const stale = { emoji: '🔥', name: 'stale' };
    const movedCopy = { emoji: '🦅', name: 'eagle' };
    const harness: HarnessSchedule = { id: 'loop-1', key: 'claude:loop:1', harness: 'claude', account: 'claude', kind: 'Cron job', name: 'Loop watch', prompt: 'Check', whenWords: 'Every 15m', paused: false, session: targetSess.key, lasts: '' };
    const host = mount(
      [
        item({ id: 's-new', name: 'Daily release', emblem: { emoji: '🚀', name: 'rocket' } }),
        item({ id: 's-bot', name: 'Security review', run: { ...blankSchedule('').run, to: 'bot', bot: 'b-sec' }, emblem: stale }),
        item({ id: 's-bot-plain', name: 'Plain bot job', run: { ...blankSchedule('').run, to: 'bot', bot: 'b-plain' }, emblem: stale }),
        item({ id: 's-sess', name: 'Ping parrot', run: { ...blankSchedule('').run, to: 'session', session: targetSess.key }, emblem: targetSess.emblem }),
        item({ id: 's-sess-moved', name: 'Ping moved', run: { ...blankSchedule('').run, to: 'session', session: movedOrig.key }, emblem: movedCopy }),
        item({ id: 's-sess-bare', name: 'Ping bare', run: { ...blankSchedule('').run, to: 'session', session: bareSess.key } }),
        item({ id: 's-cmd', name: 'Prune worktrees', run: { ...blankSchedule('').run, to: 'command', command: 'prune.sh' }, emblem: stale }),
      ],
      { botOf, sessionOf, harnessItems: [harness] },
    );
    const row = (id: string) => host.querySelector(`#schedule-${CSS.escape(id)} .ca-lane-line1`)!;
    expect(row('s-new').querySelector(':scope > .ca-emblem')?.textContent).toBe('🚀');
    expect(row('s-bot').querySelector(':scope > .ca-emblem')?.textContent).toBe('🛡️');
    expect(row('s-bot-plain').querySelector(':scope > .ca-emblem')).toBeNull();
    expect(row('s-bot-plain').querySelector(':scope > .ca-schedmark')?.getAttribute('title')).toBe('Wakes Plain');
    expect(row('s-sess').querySelector(':scope > .ca-emblem')?.textContent).toBe('🦜');
    // Keeps the moved copy's emblem from the engine even when the archived original is still hydrated in sessionOf.
    expect(row('s-sess-moved').querySelector(':scope > .ca-emblem')?.textContent).toBe('🦅');
    expect(row('s-sess-bare').querySelector(':scope > :is(.ca-emblem, .ca-schedmark)')).toBeNull();
    expect(row('s-cmd').querySelector(':scope > .ca-emblem')).toBeNull();
    expect(row('s-cmd').querySelector(':scope > .ca-schedmark')?.getAttribute('title')).toBe('Runs a shell command');
    expect(row(harness.key).querySelector(':scope > .ca-emblem')?.textContent).toBe('🦜');
  });
});

// The schedule selected never folds away (docs/guide.md): its folded section opens as it's
// selected there or moves there, and can be folded again while it's still there.
describe('useSelectedSectionOpen', () => {
  type Props = { section: string | null; selected: string | null };

  it('opens the selected schedule’s folded section, once for each schedule and section', () => {
    const folded = new Set(['paused']);
    const opened: string[] = [];
    const acts = {
      sectionFolded: (id: string) => folded.has(id),
      onOpenSection: (id: string) => {
        opened.push(id);
        folded.delete(id);
      },
    };
    const view = mountHook<void, Props>(({ section, selected }: Props) => useSelectedSectionOpen(section, selected, acts), { section: 'oneOff', selected: 's-1' });
    expect(opened).toEqual([]);
    // Paused, it moves into Paused, which is folded: Paused opens.
    view.rerender({ section: 'paused', selected: 's-1' });
    expect(opened).toEqual(['paused']);
    // Folded again with it still there, Paused stays folded.
    folded.add('paused');
    view.rerender({ section: 'paused', selected: 's-1' });
    expect(opened).toEqual(['paused']);
    // Another schedule selected there (shown from its session, say) opens it again.
    view.rerender({ section: 'paused', selected: 's-2' });
    expect(opened).toEqual(['paused', 'paused']);
    // One in no folding section opens nothing.
    view.rerender({ section: null, selected: 's-3' });
    expect(opened).toEqual(['paused', 'paused']);
  });
});
