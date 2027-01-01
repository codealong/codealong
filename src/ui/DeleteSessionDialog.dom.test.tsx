// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import { blankSchedule } from '../schedules';
import * as fx from '../testing/fixtures';
import type { ArchivedPage, ArchivedQuery, Lane, ScheduleItem, Session } from '../types';
import { DeleteSessionDialog } from './DeleteSessionDialog';

interface OpenOpts {
  lanes?: Lane[];
  schedules?: ScheduleItem[];
  hasArchived?: boolean;
  now?: number;
}

function open(session: Session, answer: (args: { key: string; stop: boolean; deleteHelpers?: string[]; keepHelpers?: string[] }) => unknown, opts: OpenOpts = {}) {
  engine.answer('session_delete', answer);
  const onClose = vi.fn();
  const onDone = vi.fn();
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(<DeleteSessionDialog session={session} lanes={opts.lanes} schedules={opts.schedules} hasArchived={opts.hasArchived} now={opts.now} onClose={onClose} onDone={onDone} />));
  const button = (label: string) => [...document.querySelectorAll('button')].find((b) => b.textContent?.trim() === label);
  const checkboxes = () => [...document.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')];
  return { root, button, checkboxes, onClose, onDone };
}

describe('DeleteSessionDialog', () => {
  const session = fx.session({ key: 'claude:claude:a1', harness: 'claude', title: 'Fix the login flake', status: 'working', ownWorktree: '/Users/me/projects/northwind-app/.claude/worktrees/brave-otter' });

  it('says what goes for good, leaves Cancel under the cursor, and deletes once told', async () => {
    const { button, onClose, onDone, root } = open(session, () => ({ done: true, message: 'Deleted “Fix the login flake”: its turn is stopped. Claude Code’s record of it is deleted.', at: null }));
    const text = document.body.textContent ?? '';
    expect(text).toContain('Delete “Fix the login flake”?');
    expect(text).toContain('deleted from Claude Code and from Codealong for good');
    expect(text).toContain('What it’s doing now stops.');
    expect(text).toContain('the worktree made for it goes unless something in it would be lost');
    // Return or a click by habit lands on Cancel, not on Delete.
    expect(document.activeElement).toBe(button('Cancel'));
    expect(engine.sent('session_delete')).toEqual([]);
    act(() => button('Delete')?.click());
    await settle();
    expect(engine.sent('session_delete')).toEqual([{ key: 'claude:claude:a1', stop: true }]);
    expect(onDone).toHaveBeenCalledWith(expect.stringContaining('Claude Code’s record of it is deleted'));
    expect(onClose).not.toHaveBeenCalled();
    act(() => root.unmount());
  });

  it('stays open saying why when the session is still running, nothing of it deleted', async () => {
    const { button, onDone, root } = open(session, () => ({ done: false, message: '“Fix the login flake” is still running, so nothing of it is deleted. Its terminal didn’t close.', at: null }));
    act(() => button('Delete')?.click());
    await settle();
    expect(document.body.textContent).toContain('is still running, so nothing of it is deleted');
    expect(onDone).not.toHaveBeenCalled();
    act(() => root.unmount());
  });

  it('stays open saying why when it isn’t deleted', async () => {
    const { button, onDone, root } = open({ ...session, status: 'idle', ownWorktree: null }, () => {
      throw new Error('Delete a session in Codealong on the machine it runs on.');
    });
    expect(document.body.textContent).not.toContain('What it’s doing now stops.');
    act(() => button('Delete')?.click());
    await settle();
    expect(document.body.textContent).toContain('on the machine it runs on');
    expect(onDone).not.toHaveBeenCalled();
    expect(button('Delete')?.disabled).toBe(false);
    act(() => root.unmount());
  });

  it('lists active, archived, and non-deletable helpers with deletable ones ticked by default', async () => {
    const now = 1_000_000;
    const hBusy = fx.session({
      key: 'claude:claude:h-busy',
      harness: 'claude',
      title: 'Run the test suite',
      status: 'working',
      live: true,
      statusSince: now - 3 * 60_000,
      lastActivity: now - 3 * 60_000,
      helper: { parent: session.key, report: true, yours: false },
    });
    const hArch = fx.session({
      key: 'codex:codex:h-arch',
      harness: 'codex',
      account: 'codex',
      title: 'Audit auth flow',
      status: 'idle',
      archived: true,
      lastActivity: now - 20 * 60_000,
      helper: { parent: session.key, report: false, yours: false },
    });
    const hSub = fx.session({
      key: 'claude:claude:h-sub',
      harness: 'claude',
      title: 'Inspect logs',
      status: 'idle',
      archived: true,
      lastActivity: now - 10 * 60_000,
      helper: { parent: hBusy.key, report: false, yours: false },
    });
    const hCursor = fx.session({
      key: 'cursor:cursor:h-cur',
      harness: 'cursor',
      account: 'cursor',
      title: 'Style check',
      status: 'idle',
      lastActivity: now - 5 * 60_000,
      helper: { parent: session.key, report: false, yours: false },
    });
    const lane = fx.lane({ sessions: [session, hBusy, hCursor] });

    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }): ArchivedPage => {
      expect(args.query?.helperParents).toEqual([session.key, hBusy.key, hCursor.key]);
      return {
        items: [
          { lane: fx.lane(), session: hArch },
          { lane: fx.lane(), session: hSub },
        ],
        total: 2,
      };
    });

    const { button, checkboxes, onDone, root } = open(session, () => ({ done: true, message: 'Deleted “Fix the login flake”. Its 3 helpers are deleted too.', at: null }), {
      lanes: [lane],
      hasArchived: true,
      now,
    });
    await settle();

    const text = document.body.textContent ?? '';
    expect(text).toContain('Also delete its 3 helpers');
    expect(text).toContain('Run the test suite');
    expect(text).toContain('working for 3m · claude');
    expect(text).toContain('Audit auth flow');
    expect(text).toContain('archived · codex');
    expect(text).toContain('Style check');
    expect(text).toContain('archived only (Cursor can’t delete)');
    expect(checkboxes()).toHaveLength(3);
    expect(checkboxes().every((c) => c.checked)).toBe(true);
    expect(button('Delete 4 sessions')).toBeTruthy();

    // Unchecking the unfinished helper disables its nested child and moves the unfinished helper to keepHelpers.
    act(() => checkboxes()[0].click());
    expect(checkboxes()[0].checked).toBe(false);
    expect(checkboxes()[1].disabled).toBe(true);
    expect(checkboxes()[1].checked).toBe(false);
    expect(document.body.textContent).toContain('stays with “Run the test suite”');
    expect(document.body.textContent).toContain('Unchecked unfinished helpers become sessions of your own.');
    expect(button('Delete 2 sessions')).toBeTruthy();

    act(() => button('Delete 2 sessions')?.click());
    await settle();
    expect(engine.sent('session_delete')).toEqual([
      { key: session.key, stop: true, deleteHelpers: [hArch.key], keepHelpers: [hBusy.key] },
    ]);
    expect(onDone).toHaveBeenCalled();
    act(() => root.unmount());
  });

  it('toggles Select none / Select all across deletable helpers', async () => {
    const h1 = fx.session({ key: 'claude:claude:h1', title: 'Helper one', status: 'idle', helper: { parent: session.key, report: false, yours: false } });
    const h2 = fx.session({ key: 'claude:claude:h2', title: 'Helper two', status: 'idle', helper: { parent: session.key, report: false, yours: false } });
    const lane = fx.lane({ sessions: [session, h1, h2] });

    const { button, checkboxes, root } = open(session, () => ({ done: true, message: 'Deleted.', at: null }), { lanes: [lane] });
    expect(button('Select none')).toBeTruthy();
    expect(button('Delete 3 sessions')).toBeTruthy();

    act(() => button('Select none')?.click());
    expect(checkboxes().every((c) => !c.checked)).toBe(true);
    expect(button('Select all')).toBeTruthy();
    expect(button('Delete')).toBeTruthy();
    expect(document.body.textContent).toContain('Unchecked helpers aren’t deleted: they’re archived instead.');

    act(() => button('Delete')?.click());
    await settle();
    expect(engine.sent('session_delete')).toEqual([{ key: session.key, stop: true }]);
    act(() => root.unmount());
  });

  it('warns when unfinished schedules still send to the session being deleted', () => {
    const active: ScheduleItem = {
      ...blankSchedule('/r'),
      id: 's-follow',
      name: 'Monday check-in',
      whenWords: 'Once 2027-01-04 9:00',
      run: { ...blankSchedule('/r').run, to: 'session', session: session.key },
      runs: [],
      asked: 0,
    };
    const finished: ScheduleItem = { ...active, id: 's-done', name: 'Old check', finished: 100 };
    const { root } = open(session, () => ({ done: true, message: 'Deleted.', at: null }), { schedules: [active, finished] });
    const alert = document.querySelector('[role="alert"]');
    expect(alert?.textContent).toBe(
      'The schedule “Monday check-in” sends to this session. Its next run will start a fresh session without this conversation.',
    );
    act(() => root.unmount());
  });
});
