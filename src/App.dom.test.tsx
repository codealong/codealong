// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { act, engine, press, settle } from './testing/dom';
import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import { readDraft, sideDraft, writeDraft } from './drafts';
import { pageHistoryStop } from './history';
import { showSides } from './side';
import { board as makeBoard, bot as makeBot, devicesView, lane as makeLane, pr as makePr, prItem as makePrItem, session as makeSession, todo as makeTodo } from './testing/fixtures';
import type { ShortcutKeys } from './types';
import type { AppCommands, CommandName, ServerCommands } from './wire/commands';

type Commands = ServerCommands & AppCommands;
type Reply<K extends CommandName> = Commands[K]['result'] | ((args: Record<string, unknown>) => Commands[K]['result']);

// jsdom does not ship matchMedia or ResizeObserver.
if (!window.matchMedia) {
  window.matchMedia = ((query: string) => ({
    matches: false,
    media: query,
    onchange: null,
    addListener: () => {},
    removeListener: () => {},
    addEventListener: () => {},
    removeEventListener: () => {},
    dispatchEvent: () => false,
  })) as typeof window.matchMedia;
}
if (!globalThis.ResizeObserver) {
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}
if (!Element.prototype.scrollIntoView) {
  Element.prototype.scrollIntoView = () => {};
}

/** Answers what the main window asks of the engine as it opens, with `board` for the board, and
 *  says which commands it answered. */
function stubEngine(board: ReturnType<typeof makeBoard>): CommandName[] {
  const stubbed: CommandName[] = [];
  const stub = <K extends CommandName>(cmd: K, reply: Reply<K>) => {
    stubbed.push(cmd);
    engine.answer(cmd, reply);
  };
  const emptyPage = { items: [], before: null, after: 0 };
  stub('get_board', board);
  stub('devices', devicesView());
  stub('team_counts', {});
  stub('team_bots', { teams: [], bots: [] });
  stub('team_lanes', { people: [], lanes: [], prs: {} });
  stub('team_view', null);
  stub('setup_needed', false);
  stub('boards_list', []);
  stub('desktop_pins', []);
  stub('bar_mode', { mode: 'floating', notch: null, keepOpen: false });
  stub('terminal_windows', []);
  stub('update_status', { current: '0.38.0', state: 'idle' });
  stub('quick_shortcut', (args) => ({ which: (args.which as ShortcutKeys | undefined) ?? 'quick', shortcut: '', error: null }));
  stub('session_windows', []);
  stub('take_opened_link', null);
  stub('side_get', null);
  stub('session_page', emptyPage);
  stub('session_files', () => ({ bundles: [] }));
  stub('session_newer', emptyPage);
  stub('session_way', { kind: 'typed', app: 'Terminal' });
  stub('session_stream', null);
  return stubbed;
}

/** Opens the main window on the page, runs `check` once the board shows, and closes it. */
async function withApp(check: (container: HTMLElement) => void | Promise<void>): Promise<void> {
  const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
  const container = document.createElement('div');
  document.body.appendChild(container);
  const root = createRoot(container);
  try {
    await act(async () => {
      root.render(createElement(App));
    });
    await settle();
    await settle();
    await check(container);
    expect(errorSpy).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    container.remove();
    errorSpy.mockRestore();
  }
}

// The board listener remembers the latest revision across mounts.
let revSeq = 10;
const nextRev = () => ++revSeq;
const pushBoard = async (next: ReturnType<typeof makeBoard>) => {
  await act(async () => {
    engine.emit('board', { rev: next.rev, full: next });
  });
  await settle();
  await settle();
};

const writeBox = (el: HTMLTextAreaElement, text: string) => {
  Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(el, text);
  el.dispatchEvent(new Event('input', { bubbles: true }));
};

async function openNewDraft(c: HTMLElement, laneId: string) {
  await act(async () => {
    engine.emit('reveal', {
      kind: 'new',
      draft: {
        spec: { laneId, account: 'claude', place: 'background', prompt: '', worktree: false },
        does: 'Starts in the background.',
        placeLabel: 'Background',
        harness: 'claude',
      },
    });
  });
  await settle();
  const newBox = c.querySelector<HTMLTextAreaElement>('.ca-newsess textarea')!;
  expect(newBox).not.toBeNull();
  act(() => {
    newBox.focus();
    writeBox(newBox, 'first prompt for new session');
  });
  expect(document.activeElement).toBe(newBox);
  return newBox;
}

describe('App root smoke', () => {
  it('mounts against the stand-in engine and renders sessions from the board', async () => {
    const now = Date.now();
    const session = makeSession({
      key: 'claude:claude:smoke-1',
      id: 'smoke-1',
      title: 'Verify root shell mount',
      status: 'unread',
      live: true,
      lastActivity: now - 10_000,
      statusSince: now - 10_000,
    });
    const lane = makeLane({ id: '/r/smoke', path: '/r/smoke', project: 'Acme', repo: 'smoke', callsign: 'smoke', sessions: [session] });
    const board = makeBoard({
      generatedAt: now,
      rev: 1,
      loading: false,
      lanes: [lane],
      projects: [{ name: 'Acme', lanes: 1, repos: [{ name: 'smoke', lanes: 1, folder: false }] }],
    });

    const stubbed = stubEngine(board);
    await withApp((container) => {
      expect(container.textContent).toContain('Verify root shell mount');
      expect(engine.unanswered).toEqual([]);
      const called = new Set(engine.calls.map((c) => c.cmd));
      expect(stubbed.filter((cmd) => !called.has(cmd))).toEqual([]);
    });
  });
});

describe('the row selected, across a relaunch', () => {
  const now = Date.now();
  const at = (key: string, title: string, ago: number) =>
    makeSession({ key, id: key.split(':').pop()!, title, status: 'unread', live: true, lastActivity: now - ago, statusSince: now - ago });
  // Sorted by status, Sessions lists the one waiting longest first: `top`, then `below`.
  const top = at('claude:claude:northwind-top', 'Waiting longer', 60_000);
  const below = at('claude:claude:northwind-below', 'Waiting less', 10_000);
  const boardOf = (sessions: ReturnType<typeof makeSession>[]) =>
    makeBoard({
      generatedAt: now,
      rev: 1,
      loading: false,
      lanes: [makeLane({ id: '/r/northwind', path: '/r/northwind', project: 'Northwind', repo: 'northwind', callsign: 'northwind', sessions })],
      projects: [{ name: 'Northwind', lanes: 1, repos: [{ name: 'northwind', lanes: 1, folder: false }] }],
    });
  const board = boardOf([below, top]);
  const rowKey = (s: { key: string }) => `/r/northwind::${s.key}`;
  const kept = () => JSON.parse(window.localStorage.getItem('codealong.selected') ?? '{}') as Record<string, string>;
  /** The sessions whose conversation the panel read, in order. */
  const read = () => engine.sent('session_page').map((a) => a.key);

  it('opens on the session it was left on, not the top one', async () => {
    window.localStorage.setItem('codealong.view', 'sessions');
    window.localStorage.setItem('codealong.selected', JSON.stringify({ sessions: rowKey(below) }));
    stubEngine(board);
    await withApp(() => {
      expect(read()).toContain(below.key);
      expect(read()).not.toContain(top.key);
    });
  });

  it('keeps the row the panel showed, even when the key picked was another view’s', async () => {
    // A todo was picked before going to Sessions: the panel shows the top session, and that's kept.
    window.localStorage.setItem('codealong.selected', JSON.stringify({ todo: 'todo:northwind-chosen' }));
    stubEngine(board);
    await withApp(() => {
      expect(read()).toContain(top.key);
      expect(kept()).toEqual({ todo: 'todo:northwind-chosen', sessions: rowKey(top) });
    });
    // Next launch, `below` has waited longest and tops the list: the panel is on the one it showed.
    const reordered = boardOf([at(below.key, below.title, 120_000), top]);
    stubEngine(reordered);
    await withApp(() => {
      expect(read()).toContain(top.key);
      expect(read()).not.toContain(below.key);
    });
  });

  it.each([false, true])('keeps the replacement selected after Done archives an idle session (searching %s)', async (searching) => {
    const idle = { ...at('claude:claude:northwind-idle', 'Waiting less', 10_000), status: 'idle' as const };
    const initial = boardOf([idle, top]);
    const archived = { lane: { ...initial.lanes[0], sessions: [] }, session: { ...idle, archived: true, done: { at: now + 1, until: now + 86_400_000 } } };
    window.localStorage.setItem('codealong.view', 'sessions');
    window.localStorage.setItem('codealong.selected', JSON.stringify({ sessions: rowKey(idle) }));
    stubEngine(initial);
    engine.answer('search_text', { hits: [], building: false, off: false });
    engine.answer('session_done', { done: true, message: 'Archived.', at: now + 1 });
    engine.answer('archived_sessions', { items: [archived], total: 1, nextCursor: null });
    await withApp(async (c) => {
      const shown = () => c.querySelector('.ca-sessinsp')?.getAttribute('data-shows-session');
      if (searching) {
        press('Alt+Cmd+F');
        const find = c.querySelector<HTMLInputElement>('.ca-listfind input')!;
        await act(async () => {
          Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(find, 'Waiting');
          find.dispatchEvent(new Event('input', { bubbles: true }));
          find.blur();
        });
      }
      expect(shown()).toBe(idle.key);
      await act(async () => { press('Shift+Cmd+E'); });
      expect(engine.sent('session_done')).toMatchObject([{ key: idle.key }]);
      expect(shown()).toBe(top.key);
      // Once the engine drops it from the live board it can be fetched by key, even with the fold shut.
      await pushBoard({ ...boardOf([top]), rev: nextRev(), generatedAt: now + 2, archivedRev: 1, archivedCounts: { Northwind: 1 } });
      expect(shown()).toBe(top.key);
      expect(kept().sessions).toBe(rowKey(top));
      // Opening the fold can't pull it back either. Picking its archived row still opens it.
      if (!searching) await act(async () => { c.querySelector<HTMLButtonElement>('.ca-archived .ca-bay button')!.click(); });
      await settle();
      expect(shown()).toBe(top.key);
      const saved = document.getElementById('row-' + rowKey(idle))!;
      await act(async () => { saved.dispatchEvent(new MouseEvent('mousedown', { bubbles: true })); });
      expect(shown()).toBe(idle.key);
    });
  });

  // Asked 2026-12-24: two stuck helpers couldn't be marked done. The window went on to the next as the
  // engine held each, so pressing again, as the toast says to, landed on another session.
  it.each([
    ['stuck in its turn', 'northwind-stuck', { stalledSince: now - 7_200_000 }, 0],
    ['stuck on what it left running', 'northwind-polls', { stalledSince: now - 7_200_000, background: 'gh run watch' }, 1],
  ])('stays on a session %s that Done is held on, so that Done again ends that one', async (_, id, over, asksFirst) => {
    const stuck = { ...at(`antigravity:antigravity:${id}`, 'Waits on the queue', 90_000), status: 'needs' as const, ...over };
    window.localStorage.setItem('codealong.view', 'sessions');
    window.localStorage.setItem('codealong.selected', JSON.stringify({ sessions: rowKey(stuck) }));
    stubEngine(boardOf([stuck, top]));
    engine.answer('session_done', (a: Record<string, unknown>) => (a.stop ? { done: true, message: 'Done.', at: now + 1 } : { done: false, message: '“Waits on the queue” is still at it.' }));
    await withApp(async (c) => {
      const shown = () => c.querySelector('.ca-sessinsp')?.getAttribute('data-shows-session');
      const done = async () => {
        await act(async () => { press('Shift+Cmd+E'); });
        await settle();
      };
      expect(shown()).toBe(stuck.key);
      await done();
      expect(shown()).toBe(stuck.key);
      expect(engine.sent('session_done')).toHaveLength(asksFirst);
      await done();
      expect(engine.sent('session_done').at(-1)).toMatchObject({ key: stuck.key, stop: true });
      expect(engine.sent('session_done').map((a) => a.key)).not.toContain(top.key);
      expect(shown()).toBe(top.key);
    });
  });

  it.each([true, false])('keeps the New session draft focused when the session behind it is archived (replacement %s)', async (replacement) => {
    const remaining = replacement ? [top] : [];
    const initial = boardOf([below, ...remaining]);
    window.localStorage.setItem('codealong.view', 'sessions');
    const archived = { lane: { ...initial.lanes[0], sessions: [] }, session: { ...below, archived: true } };
    window.localStorage.setItem('codealong.selected', JSON.stringify({ sessions: rowKey(below) }));
    stubEngine(initial);
    engine.answer('archived_sessions', { items: [archived], total: 1, nextCursor: null });
    await withApp(async (c) => {
      expect(read()).toContain(below.key);
      const newBox = await openNewDraft(c, '/r/northwind');
      await pushBoard({ ...boardOf(remaining), rev: nextRev(), generatedAt: now + 2, archivedRev: 1, archivedCounts: { Northwind: 1 } });
      expect(engine.sent('archived_sessions')).toMatchObject([{ query: { keys: [below.key] } }]);
      expect(c.querySelector('.ca-newsess textarea')).toBe(newBox);
      expect(document.activeElement).toBe(newBox);
      expect(newBox.value).toBe('first prompt for new session');
    });
  });

  it('shows the top one in place of a session that has gone since', async () => {
    window.localStorage.setItem('codealong.selected', JSON.stringify({ sessions: rowKey({ key: 'claude:claude:northwind-gone' }) }));
    stubEngine(board);
    await withApp(() => {
      expect(read()).toContain(top.key);
    });
  });
});

describe('a bot’s helper the panel shows', () => {
  // Asked 2026-12-17: replied to, a bot's helper went to work, left the bot's rows (which list its
  // helpers only while they want you) and took the panel to another session of its worktree.
  it('stays listed, and in the panel, while it works', async () => {
    const now = Date.now();
    const at = (key: string, title: string, status: 'idle' | 'working' | 'unread', over: Partial<ReturnType<typeof makeSession>> = {}) =>
      makeSession({ key, id: key.split(':').pop()!, title, status, live: true, lastActivity: now - 10_000, statusSince: now - 10_000, ...over });
    const head = at('claude:claude:kestrel-bot', 'Kestrel watch', 'idle', { bot: { id: 'b-kestrel', slug: 'kestrel', name: 'Kestrel', n: 1, current: true } });
    const helper = at('claude:claude:kestrel-helper', 'Bump the image', 'working', { helper: { parent: head.key, report: true } });
    const other = at('claude:claude:kestrel-other', 'Something else here', 'unread');
    const board = makeBoard({
      generatedAt: now,
      rev: 1,
      loading: false,
      lanes: [makeLane({ id: '/r/kestrel', path: '/r/kestrel', project: 'Kestrel', repo: 'kestrel', callsign: 'kestrel', sessions: [head, helper, other] })],
      projects: [{ name: 'Kestrel', lanes: 1, repos: [{ name: 'kestrel', lanes: 1, folder: false }] }],
      bots: [makeBot({ id: 'b-kestrel', slug: 'kestrel', name: 'Kestrel', n: 1, project: 'Kestrel' })],
    });
    window.localStorage.setItem('codealong.view', 'sessions');
    window.localStorage.setItem('codealong.selected', JSON.stringify({ sessions: `/r/kestrel::${helper.key}` }));
    stubEngine(board);
    await withApp(() => {
      const read = engine.sent('session_page').map((a) => a.key);
      expect(read).toContain(helper.key);
      expect(read).not.toContain(other.key);
    });
  });
});

describe('a bot whose session rotates while selected', () => {
  // Asked 2026-12-22: a bot rotated from session 23 to session 24 (past 300k tokens), retiring
  // session 23 before session 24 appeared on the board; selection fell through to another bot
  // sharing the same worktree (then hydrated archived session 23) and dropped composer focus.
  const now = Date.now();
  const at = (key: string, title: string, status: 'idle' | 'working' | 'unread' | 'needs', over: Partial<ReturnType<typeof makeSession>> = {}) =>
    makeSession({ key, id: key.split(':').pop()!, title, status, live: true, lastActivity: now - 10_000, statusSince: now - 10_000, ...over });
  const infraLane = (sessions: ReturnType<typeof makeSession>[]) =>
    makeLane({ id: '/r/infra', path: '/r/infra', project: 'Northwind', repo: 'infra', callsign: 'infra', sessions });
  const topLane = (sessions: ReturnType<typeof makeSession>[]) =>
    makeLane({ id: '/r/personal', path: '/r/personal', project: 'Personal', repo: 'personal', callsign: 'personal', sessions });

  const s23 = at('claude:work:s23', 'Northwind Ops', 'idle', { bot: { id: 'b-devops', slug: 'devops', name: 'Northwind Ops', n: 23, current: true } });
  const s23Archived = { ...s23, archived: true, live: false, bot: { ...s23.bot!, current: false } };
  const s24 = at('claude:work2:s24', 'Northwind Ops', 'working', { bot: { id: 'b-devops', slug: 'devops', name: 'Northwind Ops', n: 24, current: true } });
  const sec = at('claude:work2:sec18', 'Northwind Security', 'working', { bot: { id: 'b-sec', slug: 'sec', name: 'Northwind Security', n: 18, current: true } });
  const personal = at('claude:claude:p2', 'Personal', 'unread', { bot: { id: 'b-personal', slug: 'personal', name: 'Personal', n: 2, current: true } });

  const devopsBot = (over: Partial<ReturnType<typeof makeBot>> = {}) =>
    makeBot({ id: 'b-devops', slug: 'devops', name: 'Northwind Ops', project: 'Northwind', worktree: '/r/infra', said: now - 1000, ...over });
  const secBot = makeBot({ id: 'b-sec', slug: 'sec', name: 'Northwind Security', n: 18, session: sec.key, project: 'Northwind', worktree: '/r/infra' });
  const personalBot = makeBot({ id: 'b-personal', slug: 'personal', name: 'Personal', n: 2, session: personal.key, project: 'Personal', worktree: '/r/personal' });

  const makeState = (rev: number, infraSessions: ReturnType<typeof makeSession>[], devops: ReturnType<typeof makeBot>, archivedCounts: Record<string, number> = {}) =>
    makeBoard({
      generatedAt: now + rev * 1000,
      rev,
      loading: false,
      lanes: [topLane([personal]), infraLane(infraSessions)],
      projects: [
        { name: 'Personal', lanes: 1, repos: [{ name: 'personal', lanes: 1, folder: false }] },
        { name: 'Northwind', lanes: 1, repos: [{ name: 'infra', lanes: 1, folder: false }] },
      ],
      bots: [personalBot, devops, secBot],
      archivedCounts,
      archivedRev: rev,
    });

  it('stays on the bot across a stand-in gap to the new session, keeping draft and composer focus', async () => {
    const initial = makeState(nextRev(), [s23, sec], devopsBot({ n: 23, session: s23.key }));
    const gap = makeState(nextRev(), [sec], devopsBot({ n: 24, session: undefined, kept: s24.key, past: [{ key: s23.key, n: 23, from: now - 60_000, to: now, ended: 'stale', full: true }] }), { Northwind: 1 });
    const rotated = makeState(nextRev(), [s24, sec], devopsBot({ n: 24, session: s24.key, kept: s24.key, past: [{ key: s23.key, n: 23, from: now - 60_000, to: now, ended: 'stale', full: true }] }), { Northwind: 1 });

    window.localStorage.setItem('codealong.project', 'All projects');
    window.localStorage.setItem('codealong.view', 'sessions');
    window.localStorage.setItem('codealong.selected', JSON.stringify({ sessions: `/r/infra::${s23.key}` }));
    stubEngine(initial);
    engine.answer('save_attachment', { kind: 'image', path: 'images/0123456789abcdef.png', name: 'shot.png' });
    engine.answer('bot_conversation', { start: 0, entries: [] });
    engine.answer('archived_sessions', (args: Record<string, unknown>) => {
      const keys = (args.query as { keys?: string[] } | undefined)?.keys ?? [];
      const items = keys.includes(s23.key) ? [{ lane: infraLane([]), session: s23Archived }] : [];
      return { items, total: items.length, nextCursor: null };
    });

    await withApp(async (c) => {
      // Initially showing Northwind Ops session 23 with keyboard focus and unsent text in its reply box.
      expect(c.querySelector<HTMLElement>('.ca-sessinsp')?.getAttribute('data-shows-session')).toBe(s23.key);
      const box23 = c.querySelector<HTMLTextAreaElement>('.ca-sessinsp .ca-composer textarea')!;
      act(() => {
        box23.focus();
        writeBox(box23, 'check prod logs');
      });
      expect(document.activeElement).toBe(box23);

      // Push 1: session 23 retired and archived before session 24 lands on the board.
      await pushBoard(gap);
      // Stays on Northwind Ops (its stand-in BotPanel), carrying over the draft and focus.
      expect(c.querySelector('.ca-botinsp')?.getAttribute('aria-label')).toBe('The bot Northwind Ops');
      expect(c.querySelector<HTMLElement>('.ca-sessinsp')?.getAttribute('data-shows-session')).toBeNull();
      const standInBox = c.querySelector<HTMLTextAreaElement>('.ca-botinsp .ca-composer textarea')!;
      expect(document.activeElement).toBe(standInBox);
      expect(standInBox.value).toBe('check prod logs');

      // Typing more and pasting an attachment during the gap survive when session 24 lands.
      act(() => writeBox(standInBox, 'check prod logs and alerts'));
      const pasteEvent = new Event('paste', { bubbles: true, cancelable: true });
      Object.defineProperty(pasteEvent, 'clipboardData', {
        value: { files: [new File([new Uint8Array([0x89, 0x50, 0x4e, 0x47])], 'shot.png', { type: 'image/png' })], items: [], getData: () => '' },
      });
      act(() => void standInBox.dispatchEvent(pasteEvent));
      await settle();
      await settle();
      expect(c.querySelector('.ca-botbox .ca-imgthumb img')).not.toBeNull();

      // Push 2: session 24 arrives on the board.
      await pushBoard(rotated);
      expect(c.querySelector<HTMLElement>('.ca-sessinsp')?.getAttribute('data-shows-session')).toBe(s24.key);
      const box24 = c.querySelector<HTMLTextAreaElement>('.ca-sessinsp .ca-composer textarea')!;
      expect(document.activeElement).toBe(box24);
      expect(box24.value).toBe('check prod logs and alerts');
      expect(box24.selectionStart).toBe('check prod logs and alerts'.length);
      expect(c.querySelector('.ca-sessinsp .ca-composer .ca-imgthumb img')).not.toBeNull();
      const kept = JSON.parse(window.localStorage.getItem('codealong.selected') ?? '{}') as Record<string, string>;
      expect(kept.sessions).toBe(`/r/infra::${s24.key}`);
    });
  });

  it('keeps an open New session panel open and focused when the bot behind it rotates', async () => {
    const initial = makeState(nextRev(), [s23, sec], devopsBot({ n: 23, session: s23.key }));
    const gap = makeState(nextRev(), [sec], devopsBot({ n: 24, session: undefined, kept: s24.key, past: [{ key: s23.key, n: 23, from: now - 60_000, to: now, ended: 'stale', full: true }] }), { Northwind: 1 });
    const rotated = makeState(nextRev(), [s24, sec], devopsBot({ n: 24, session: s24.key, kept: s24.key, past: [{ key: s23.key, n: 23, from: now - 60_000, to: now, ended: 'stale', full: true }] }), { Northwind: 1 });

    window.localStorage.setItem('codealong.project', 'All projects');
    window.localStorage.setItem('codealong.view', 'sessions');
    window.localStorage.setItem('codealong.selected', JSON.stringify({ sessions: `/r/infra::${s23.key}` }));
    stubEngine(initial);
    engine.answer('bot_conversation', { start: 0, entries: [] });
    engine.answer('archived_sessions', { items: [], total: 0, nextCursor: null });

    await withApp(async (c) => {
      const newBox = await openNewDraft(c, '/r/infra');

      // Rotation behind the New session panel neither closes it nor steals focus.
      await pushBoard(gap);
      expect(c.querySelector<HTMLTextAreaElement>('.ca-newsess textarea')).toBe(newBox);
      expect(document.activeElement).toBe(newBox);
      expect(newBox.value).toBe('first prompt for new session');

      await pushBoard(rotated);
      expect(c.querySelector<HTMLTextAreaElement>('.ca-newsess textarea')).toBe(newBox);
      expect(document.activeElement).toBe(newBox);
      expect(newBox.value).toBe('first prompt for new session');

      // Picking another row still closes the New session panel as usual.
      const personalRow = c.querySelector<HTMLElement>(`#row-${CSS.escape(`/r/personal::${personal.key}`)}`)!;
      await act(async () => void personalRow.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 })));
      await settle();
      expect(c.querySelector('.ca-newsess')).toBeNull();
    });
  });

  it('follows a watched orchestrator bot under its watched project even when it has no stand-in during the gap', async () => {
    const chatsLane = (sessions: ReturnType<typeof makeSession>[]) =>
      makeLane({ id: '/chats', path: '/chats', project: '', repo: 'Chats', callsign: 'Chats', startsChats: true, sessions });
    const w1 = at('claude:claude:w1', 'Northwind Watch', 'idle', {
      bot: { id: 'b-watch', slug: 'watch', name: 'Northwind Watch', n: 1, current: true },
      orchestrator: { schedule: 's-watch', project: 'Northwind', paused: false },
    });
    const w1Archived = { ...w1, archived: true, live: false, bot: { ...w1.bot!, current: false } };
    const w2 = at('claude:claude:w2', 'Northwind Watch', 'working', {
      bot: { id: 'b-watch', slug: 'watch', name: 'Northwind Watch', n: 2, current: true },
      orchestrator: { schedule: 's-watch', project: 'Northwind', paused: false },
    });
    const other = at('claude:claude:other', 'Regular work', 'unread');
    const watchBot = (over: Partial<ReturnType<typeof makeBot>> = {}) =>
      makeBot({ id: 'b-watch', slug: 'watch', name: 'Northwind Watch', project: undefined, worktree: '/chats', said: now - 1000, ...over });
    const boardFor = (rev: number, chatSessions: ReturnType<typeof makeSession>[], bot: ReturnType<typeof makeBot>, archivedCounts: Record<string, number> = {}) =>
      makeBoard({
        generatedAt: now + rev * 1000,
        rev,
        loading: false,
        lanes: [chatsLane(chatSessions), infraLane([other])],
        projects: [{ name: 'Northwind', lanes: 1, repos: [{ name: 'infra', lanes: 1, folder: false }] }],
        bots: [bot],
        archivedCounts,
        archivedRev: rev,
      });

    const initial = boardFor(nextRev(), [w1], watchBot({ n: 1, session: w1.key }));
    const gap = boardFor(nextRev(), [], watchBot({ n: 2, session: undefined, kept: w2.key, past: [{ key: w1.key, n: 1, from: now - 60_000, to: now, ended: 'stale', full: true }] }), { Elsewhere: 1 });
    const rotated = boardFor(nextRev(), [w2], watchBot({ n: 2, session: w2.key, kept: w2.key, past: [{ key: w1.key, n: 1, from: now - 60_000, to: now, ended: 'stale', full: true }] }), { Elsewhere: 1 });

    window.localStorage.setItem('codealong.project', 'Northwind');
    window.localStorage.setItem('codealong.view', 'sessions');
    window.localStorage.setItem('codealong.selected', JSON.stringify({ sessions: `/chats::${w1.key}` }));
    stubEngine(initial);
    engine.answer('bot_conversation', { start: 0, entries: [] });
    engine.answer('archived_sessions', (args: Record<string, unknown>) => {
      const keys = (args.query as { keys?: string[] } | undefined)?.keys ?? [];
      const items = keys.includes(w1.key) ? [{ lane: chatsLane([]), session: w1Archived }] : [];
      return { items, total: items.length, nextCursor: null };
    });

    await withApp(async (c) => {
      expect(c.querySelector<HTMLElement>('.ca-sessinsp')?.getAttribute('data-shows-session')).toBe(w1.key);
      const box1 = c.querySelector<HTMLTextAreaElement>('.ca-sessinsp .ca-composer textarea')!;
      act(() => {
        box1.focus();
        writeBox(box1, 'keep watching');
      });

      // Gap: watched bot has no stand-in under Northwind, so selection momentarily falls back,
      // but the bot association stays alive while `selectedKey` is unchanged.
      await pushBoard(gap);
      // Replacement arrives: follows straight to w2 with draft and composer focus restored.
      await pushBoard(rotated);
      expect(c.querySelector<HTMLElement>('.ca-sessinsp')?.getAttribute('data-shows-session')).toBe(w2.key);
      const box2 = c.querySelector<HTMLTextAreaElement>('.ca-sessinsp .ca-composer textarea')!;
      expect(box2.value).toBe('keep watching');
      expect(document.activeElement).toBe(box2);
    });
  });

  it('does not transfer focus or draft from a /side box into the live bot’s ordinary reply box on rotation', async () => {
    const initial = makeState(nextRev(), [s23, sec], devopsBot({ n: 23, session: s23.key }));
    const rotated = makeState(nextRev(), [s24, sec], devopsBot({ n: 24, session: s24.key, past: [{ key: s23.key, n: 23, from: now - 60_000, to: now, ended: 'stale', full: true }] }), { Northwind: 1 });

    window.localStorage.setItem('codealong.project', 'All projects');
    window.localStorage.setItem('codealong.view', 'sessions');
    window.localStorage.setItem('codealong.selected', JSON.stringify({ sessions: `/r/infra::${s23.key}` }));
    stubEngine(initial);
    engine.answer('bot_conversation', { start: 0, entries: [] });
    engine.answer('archived_sessions', { items: [], total: 0, nextCursor: null });

    await withApp(async (c) => {
      const box23 = c.querySelector<HTMLTextAreaElement>('.ca-sessinsp .ca-composer textarea')!;
      act(() => box23.focus());
      expect(document.activeElement).toBe(box23);
      // Toggling `/side` changes the box's purpose without firing a new `focusin`.
      act(() => {
        showSides(s23.key, { kind: 'starting', at: now });
        writeDraft(sideDraft(s23.key), 'throwaway side question');
      });
      await settle();
      expect(box23.closest('.ca-composer')?.classList.contains('is-aside')).toBe(true);

      await pushBoard(rotated);
      expect(c.querySelector<HTMLElement>('.ca-sessinsp')?.getAttribute('data-shows-session')).toBe(s24.key);
      const box24 = c.querySelector<HTMLTextAreaElement>('.ca-sessinsp .ca-composer textarea')!;
      expect(document.activeElement).not.toBe(box24);
      expect(box24.value).toBe('');
      expect(readDraft(sideDraft(s23.key))).toBe('throwaway side question');
    });
  });

  it('follows the bot without stealing focus when the keyboard is outside the composer', async () => {
    const initial = makeState(nextRev(), [s23, sec], devopsBot({ n: 23, session: s23.key }));
    const rotated = makeState(nextRev(), [s24, sec], devopsBot({ n: 24, session: s24.key, past: [{ key: s23.key, n: 23, from: now - 60_000, to: now, ended: 'stale', full: true }] }), { Northwind: 1 });

    window.localStorage.setItem('codealong.project', 'All projects');
    window.localStorage.setItem('codealong.view', 'sessions');
    window.localStorage.setItem('codealong.selected', JSON.stringify({ sessions: `/r/infra::${s23.key}` }));
    stubEngine(initial);
    engine.answer('bot_conversation', { start: 0, entries: [] });
    engine.answer('archived_sessions', { items: [], total: 0, nextCursor: null });

    await withApp(async (c) => {
      const outside = c.querySelector<HTMLButtonElement>('.ca-sidetoggle')!;
      act(() => outside.focus());
      expect(document.activeElement).toBe(outside);

      await pushBoard(rotated);
      expect(c.querySelector<HTMLElement>('.ca-sessinsp')?.getAttribute('data-shows-session')).toBe(s24.key);
      expect(document.activeElement).toBe(outside);
    });
  });

  it('keeps a drilled PR panel mounted without remounting across a bot rotation', async () => {
    const pr = makePr({ number: 58, title: 'Fix sync', url: 'https://github.com/northwind/infra/pull/58' });
    const prRow = makePrItem({ repoSlug: 'northwind/infra', project: 'Northwind', number: 58, title: 'Fix sync' });
    const withPr = (b: ReturnType<typeof makeBoard>) => ({
      ...b,
      lanes: b.lanes.map((l) => (l.id === '/r/infra' ? { ...l, repoSlug: 'northwind/infra', pr } : l)),
      prs: [prRow],
    });
    const initial = withPr(makeState(nextRev(), [s23, sec], devopsBot({ n: 23, session: s23.key })));
    const gap = withPr(makeState(nextRev(), [sec], devopsBot({ n: 24, session: undefined, kept: s24.key, past: [{ key: s23.key, n: 23, from: now - 60_000, to: now, ended: 'stale', full: true }] }), { Northwind: 1 }));
    const rotated = withPr(makeState(nextRev(), [s24, sec], devopsBot({ n: 24, session: s24.key, kept: s24.key, past: [{ key: s23.key, n: 23, from: now - 60_000, to: now, ended: 'stale', full: true }] }), { Northwind: 1 }));

    window.localStorage.setItem('codealong.project', 'All projects');
    window.localStorage.setItem('codealong.view', 'sessions');
    window.localStorage.setItem('codealong.selected', JSON.stringify({ sessions: `/r/infra::${s23.key}` }));
    stubEngine(initial);
    engine.answer('pr_detail', { bodyHtml: '', mergeable: 'MERGEABLE', commits: 1, reviews: [], requested: [], comments: [], files: [], moreFiles: false });
    engine.answer('bot_conversation', { start: 0, entries: [] });
    engine.answer('archived_sessions', { items: [], total: 0, nextCursor: null });

    await withApp(async (c) => {
      const prChip = c.querySelector<HTMLElement>('.ca-sessinsp .ca-pr')!;
      expect(prChip).not.toBeNull();
      await act(async () => prChip.click());
      await settle();
      const prPanel = c.querySelector<HTMLElement>('.ca-prpanel')!;
      expect(prPanel).not.toBeNull();

      // Rotation across stand-in gap and onto session 24 keeps the exact same PrInspector DOM node mounted.
      await pushBoard(gap);
      expect(c.querySelector<HTMLElement>('.ca-prpanel')).toBe(prPanel);
      await pushBoard(rotated);
      expect(c.querySelector<HTMLElement>('.ca-prpanel')).toBe(prPanel);
    });
  });

  it('keeps an earlier archived session open when selected on purpose instead of redirecting to the current session', async () => {
    const board = makeState(nextRev(), [s24, sec], devopsBot({ n: 24, session: s24.key, past: [{ key: s23.key, n: 23, from: now - 60_000, to: now, ended: 'stale', full: true }] }), { Northwind: 1 });

    window.localStorage.setItem('codealong.project', 'All projects');
    window.localStorage.setItem('codealong.view', 'sessions');
    window.localStorage.setItem('codealong.selected', JSON.stringify({ sessions: `/r/infra::${s23.key}` }));
    stubEngine(board);
    engine.answer('bot_conversation', { start: 0, entries: [] });
    engine.answer('archived_sessions', (args: Record<string, unknown>) => {
      const keys = (args.query as { keys?: string[] } | undefined)?.keys ?? [];
      const items = keys.includes(s23.key) ? [{ lane: infraLane([]), session: s23Archived }] : [];
      return { items, total: items.length, nextCursor: null };
    });

    await withApp(async (c) => {
      expect(c.querySelector<HTMLElement>('.ca-sessinsp')?.getAttribute('data-shows-session')).toBe(s23.key);
      // Even after a later board push, stays on archived session 23.
      const r = nextRev();
      await pushBoard({ ...board, rev: r, generatedAt: now + r * 1000 });
      expect(c.querySelector<HTMLElement>('.ca-sessinsp')?.getAttribute('data-shows-session')).toBe(s23.key);
    });
  });
});

describe('the sidebar, with a session’s panel taking the whole window', () => {
  // Asked 2026-12-18: expanded (⇧⌘F), the panel hides the sidebar, and the sidebar's button and
  // ⌃⌘S only folded and unfolded it out of sight, so neither did anything you could see.
  const now = Date.now();
  const session = makeSession({ key: 'claude:claude:osprey-1', id: 'osprey-1', title: 'Tidy the parser', status: 'unread', live: true, lastActivity: now - 10_000, statusSince: now - 10_000 });
  const board = makeBoard({
    generatedAt: now,
    rev: 1,
    loading: false,
    lanes: [makeLane({ id: '/r/osprey', path: '/r/osprey', project: 'Osprey', repo: 'osprey', callsign: 'osprey', sessions: [session] })],
    projects: [{ name: 'Osprey', lanes: 1, repos: [{ name: 'osprey', lanes: 1, folder: false }] }],
  });
  const body = (c: HTMLElement) => c.querySelector('.ca-win-body')!.classList;
  const button = (c: HTMLElement) => c.querySelector<HTMLButtonElement>('.ca-sidetoggle')!;
  const expanded = () => {
    window.localStorage.setItem('codealong.view', 'sessions');
    window.localStorage.setItem('codealong.sessionPanelMax', '1');
    // Folded to its rail before the panel took the window: back, it shows the sidebar itself.
    window.localStorage.setItem('codealong.sidebarCollapsed', '1');
    stubEngine(board);
  };

  it('comes back, open, from its button', async () => {
    expanded();
    await withApp(async (c) => {
      expect(body(c).contains('is-panel-max')).toBe(true);
      expect(button(c).getAttribute('aria-label')).toBe('Show sidebar');
      await act(async () => button(c).click());
      expect(body(c).contains('is-panel-max')).toBe(false);
      expect(body(c).contains('is-railed')).toBe(false);
      expect(button(c).getAttribute('aria-label')).toBe('Hide sidebar');
    });
  });

  it('comes back, open, from ⌃⌘S pressed in the session’s box', async () => {
    expanded();
    await withApp(async (c) => {
      // Where the keyboard usually is with the panel taking the window.
      const box = c.querySelector<HTMLTextAreaElement>('.ca-sessinsp textarea')!;
      act(() => box.focus());
      expect(document.activeElement).toBe(box);
      await act(async () => {
        press('Ctrl+Cmd+S');
      });
      expect(body(c).contains('is-panel-max')).toBe(false);
      expect(body(c).contains('is-railed')).toBe(false);
    });
  });

  it('folds to its rail and back as before, with the panel beside the list', async () => {
    window.localStorage.setItem('codealong.view', 'sessions');
    stubEngine(board);
    await withApp(async (c) => {
      expect(body(c).contains('is-railed')).toBe(true);
      await act(async () => button(c).click());
      expect(body(c).contains('is-railed')).toBe(false);
      await act(async () => button(c).click());
      expect(body(c).contains('is-railed')).toBe(true);
    });
  });
});

describe('Queue', () => {
  const now = Date.now();
  const waits = (key: string, project: string, over: object = {}) => ({ lane: project, session: makeSession({ key, id: key.split(':').pop()!, title: `${key.split(':').pop()} waits`, status: 'unread', live: true, lastActivity: now - 10_000, statusSince: now - 10_000, ...over }) });
  const hosted = waits('claude:claude:hosted', 'Northwind', { hosted: true, openTarget: 's|claude:claude:hosted|hosted' });
  const other = waits('claude:claude:other', 'Atlas');
  const boardOf = (loading: boolean) =>
    makeBoard({
      generatedAt: now,
      rev: nextRev(),
      loading,
      lanes: [hosted, other].map(({ lane, session }) =>
        makeLane({ id: `/r/${lane}`, path: `/r/${lane}`, project: lane, repo: lane.toLowerCase(), callsign: lane.toLowerCase(), sessions: [session], targets: session.hosted ? [{ id: session.openTarget, icon: 'terminal', label: 'Show in main window', detail: null, kbd: null, disabled: false, group: 'session' }] : [] }),
      ),
      projects: ['Northwind', 'Atlas'].map((name) => ({ name, lanes: 1, repos: [{ name: name.toLowerCase(), lanes: 1, folder: false }] })),
    });
  const open = (project: string) => {
    window.localStorage.setItem('codealong.view', 'queue');
    window.localStorage.setItem('codealong.project', project);
  };
  const button = (c: HTMLElement, text: string) => [...c.querySelectorAll<HTMLButtonElement>('.ca-waiting button')].find((b) => b.textContent?.includes(text));

  const selected = (c: HTMLElement) => c.querySelector('.ca-queue .ca-queuerow.is-selected')?.textContent;
  const arrow = (c: HTMLElement, name: string) => c.querySelector<HTMLButtonElement>(`.ca-histnav [aria-label="${name}"]`)!;
  const key = async (chord: string) => {
    await act(async () => { press(chord); });
    await settle();
  };

  it('goes back and forward through Queue from its box even after a quick Next', async () => {
    open('All projects');
    window.localStorage.setItem('codealong.sessionHistory', JSON.stringify({ keys: [hosted.session.key], at: 0 }));
    stubEngine(boardOf(false));
    await withApp(async (c) => {
      const first = selected(c);
      expect(first).toContain('waits');
      await key('Cmd+]');
      const next = selected(c);
      expect(next).toContain('waits');
      expect(next).not.toBe(first);
      expect(arrow(c, 'Back').title).toContain('· Queue');
      act(() => c.querySelector<HTMLTextAreaElement>('.ca-waiting textarea')!.focus());
      await key('Ctrl+-');
      expect(selected(c)).toBe(first);
      await key('Ctrl+Shift+-');
      expect(selected(c)).toBe(next);
      await act(async () => arrow(c, 'Back').click());
      expect(selected(c)).toBe(first);
      await act(async () => arrow(c, 'Forward').click());
      expect(selected(c)).toBe(next);
    });
  });

  it('remembers the previous card when you click another row right away', async () => {
    open('All projects');
    stubEngine(boardOf(false));
    await withApp(async (c) => {
      const first = selected(c);
      await act(async () => { c.querySelector('.ca-queuerow:not(.is-selected)')!.dispatchEvent(new MouseEvent('mousedown', { bubbles: true })); });
      expect(selected(c)).not.toBe(first);
      await key('Ctrl+-');
      expect(selected(c)).toBe(first);
    });
  });

  it('keeps the project you were in across Queue, PRs and Todo and skips a removed card', async () => {
    open('Atlas');
    const pr = makePrItem({ project: 'Northwind', repoSlug: 'northwind/app' });
    const todo = makeTodo({ project: 'Northwind', title: 'Review the launch' });
    const keys = [
      pageHistoryStop('queue', 'Northwind', null, hosted.session.key),
      pageHistoryStop('prs', 'All projects', pr.key),
      pageHistoryStop('todo', 'All projects', `todo:${todo.id}`),
      pageHistoryStop('queue', 'Atlas', 'todo:gone'),
    ];
    window.localStorage.setItem('codealong.sessionHistory', JSON.stringify({ keys, at: keys.length - 1 }));
    stubEngine({ ...boardOf(false), prs: [pr], todos: [todo] });
    engine.answer('pr_detail', { bodyHtml: '', mergeable: 'MERGEABLE', commits: 1, reviews: [], requested: [], comments: [], files: [], moreFiles: false });
    const project = () => window.localStorage.getItem('codealong.project');
    await withApp(async (c) => {
      expect(selected(c)).toContain('other waits');
      await key('Ctrl+-');
      expect(c.querySelector('.ca-todoinsp-title')).not.toBeNull();
      expect(project()).toBe('All projects');
      await key('Ctrl+-');
      expect(c.querySelector('.ca-prpanel')).not.toBeNull();
      await key('Ctrl+-');
      expect(project()).toBe('Northwind');
      expect(selected(c)).toContain('hosted waits');
      await key('Ctrl+Shift+-');
      expect(c.querySelector('.ca-prpanel')).not.toBeNull();
      expect(project()).toBe('All projects');
      await key('Ctrl+Shift+-');
      expect(c.querySelector('.ca-todoinsp-title')).not.toBeNull();
      await key('Ctrl+Shift+-');
      expect(project()).toBe('Atlas');
      expect(selected(c)).toContain('other waits');
    });
  });

  it('reopens the last card in Queue after Mark as done takes it off the live board', async () => {
    open('Atlas');
    const initial = boardOf(false);
    const archived = { lane: { ...initial.lanes[1], sessions: [] }, session: { ...other.session, archived: true } };
    stubEngine(initial);
    engine.answer('session_done', { done: true, message: 'Archived.', at: now + 1 });
    engine.answer('archived_sessions', { items: [archived], total: 1, nextCursor: null });
    await withApp(async (c) => {
      expect(selected(c)).toContain('other waits');
      await key('Shift+Cmd+E');
      expect(engine.sent('session_done')).toMatchObject([{ key: other.session.key }]);
      await pushBoard({ ...initial, rev: nextRev(), generatedAt: now + 2, lanes: [initial.lanes[0], archived.lane], archivedRev: 1, archivedCounts: { Atlas: 1 } });
      expect(c.querySelector('.ca-waiting-empty')).not.toBeNull();
      expect(arrow(c, 'Back').title).toContain('other waits · Queue');
      await key('Ctrl+-');
      expect(c.querySelector('.ca-waiting')?.textContent).toContain('other waits');
      expect(c.querySelector('.ca-queue .ca-queuerow')).toBeNull();
    });
  });

  it('shows a session Codealong runs in Sessions, where it lives, from its card', async () => {
    open('Northwind');
    stubEngine(boardOf(false));
    await withApp(async (c) => {
      expect(c.querySelector('.ca-queue .ca-queuerow.is-selected')?.textContent).toContain('hosted waits');
      const shows = button(c, 'Show in Sessions');
      expect(shows).toBeDefined();
      await act(async () => shows!.click());
      await settle();
      expect(c.querySelector('.ca-queue')).toBeNull();
      expect(engine.sent('session_page').map((a) => a.key)).toContain(hosted.session.key);
      expect(engine.sent('open_target')).toEqual([]);
      await key('Ctrl+-');
      expect(selected(c)).toContain('hosted waits');
      await key('Ctrl+Shift+-');
      expect(c.querySelector('.ca-sessinsp')?.getAttribute('data-shows-session')).toBe(hosted.session.key);
    });
  });

  it('is the list alone until the board is read, as every view is', async () => {
    open('Northwind');
    stubEngine(boardOf(true));
    await withApp((c) => {
      const body = c.querySelector('.ca-win-body.is-loading')!;
      expect(body.querySelector(':scope > .ca-queue')).not.toBeNull();
      expect(body.querySelectorAll(':scope > .ca-insp, :scope > .ca-queue ~ .ca-resizer')).toHaveLength(0);
    });
  });
});
