import { describe, expect, it } from 'vitest';
import { prRowOf, sessionIndexOf, sessionItemOf, type ListRow } from './boardLists';
import { standIn } from './bots';
import { sessionHomes, type LaneItem } from './lanes';
import { panelKindOf, panelMaxed, selectedBotId, selectedRow, shownSessionOf, type PanelOn, type SelectionHas, type ShownSessionOn } from './mainSelection';
import { VIEWS, type View } from './mainViews';
import * as fx from './testing/fixtures';
import { todoItem } from './todos';

// What the main window has selected and what its panel shows for it (mainSelection.ts).

const kestrel = fx.session({ key: 'claude:northwind:kestrel' });
const atlas = fx.session({ key: 'claude:northwind:atlas' });
const app = fx.lane({ id: '/r/northwind/app', sessions: [kestrel] });
const docs = fx.lane({ id: '/r/northwind/docs', sessions: [atlas] });
const row = { kestrel: sessionItemOf({ lane: app, session: kestrel }), atlas: sessionItemOf({ lane: docs, session: atlas }) };
const head = (lane: typeof app): LaneItem => ({ kind: 'lane', key: lane.id, lane });
const pr = prRowOf(fx.prItem({ number: 7 }), new Map(), sessionIndexOf([]));
const merged = prRowOf(fx.prItem({ number: 8, state: 'merged' }), new Map(), sessionIndexOf([]));
const todo = (id: string) => todoItem(fx.todo({ id }), new Map(), sessionHomes([app, docs]), new Map());
const open = todo('t1');
const done = todo('t2');

const NONE: SelectionHas = { todoItems: [], prRows: [], held: undefined, chosenLane: undefined };
const selected = (view: View, key: string | null, visible: ListRow[], has: Partial<SelectionHas> = {}) => selectedRow(view, key, visible, { ...NONE, ...has })?.key ?? null;

describe('the row selected', () => {
  it('is the one the list has by the key selected', () => {
    expect(selected('sessions', row.atlas.key, [row.kestrel, row.atlas])).toBe(row.atlas.key);
    expect(selected('prs', pr.key, [merged, pr])).toBe(pr.key);
    expect(selected('todo', open.key, [done, open])).toBe(open.key);
  });

  it('is the top session with nothing selected, else the top row, else none', () => {
    expect(selected('sessions', null, [head(app), row.kestrel, row.atlas])).toBe(row.kestrel.key);
    expect(selected('prs', null, [pr, merged])).toBe(pr.key);
    expect(selected('sessions', null, [])).toBeNull();
  });

  it('stays on a session listed under another worktree now', () => {
    // Its commands moved to docs: the same session, under another worktree's key.
    const moved = sessionItemOf({ lane: docs, session: kestrel });
    expect(selected('sessions', row.kestrel.key, [row.atlas, moved])).toBe(moved.key);
  });

  it('stays on its worktree when the selected session’s line goes, not on the top', () => {
    const other = fx.session({ key: 'claude:northwind:other' });
    const beside = sessionItemOf({ lane: app, session: other });
    expect(selected('sessions', row.kestrel.key, [row.atlas, beside])).toBe(beside.key);
    // Nothing of its worktree is left: the top session.
    expect(selected('sessions', row.kestrel.key, [head(docs), row.atlas])).toBe(row.atlas.key);
  });

  it('stays on a session whose section is folded rather than jumping to another', () => {
    expect(selected('sessions', row.kestrel.key, [row.atlas], { activeSessions: [row.kestrel, row.atlas] })).toBe(row.kestrel.key);
  });

  it('keeps a hydrated archived session selected even when it sits past the loaded archived pages', () => {
    const old = fx.session({ key: 'claude:northwind:archived-old', archived: true });
    const archivedRow = sessionItemOf({ lane: app, session: old });
    expect(selected('sessions', archivedRow.key, [row.atlas], { archivedSelected: archivedRow })).toBe(archivedRow.key);
    // Once unarchived and back in visible, the live visible row wins.
    const liveAgain = sessionItemOf({ lane: docs, session: { ...old, archived: false } });
    expect(selected('sessions', archivedRow.key, [row.atlas, liveAgain], { archivedSelected: archivedRow })).toBe(liveAgain.key);
  });

  it('holds a session you’re moving in Sessions until its copy takes its place', () => {
    expect(selected('sessions', row.kestrel.key, [row.atlas], { held: row.kestrel })).toBe(row.kestrel.key);
  });

  it('is a worktree selected by its id in Sessions, whether the list has its heading or not', () => {
    expect(selected('sessions', app.id, [row.atlas], { chosenLane: head(app) })).toBe(app.id);
    expect(selected('sessions', app.id, [row.atlas, head(app)])).toBe(app.id);
  });

  it('keeps a todo that left the list in the panel, in Todo and on a Kanban', () => {
    const has = { todoItems: [open, done] };
    expect(selected('todo', done.key, [open], has)).toBe(done.key);
    expect(selected('kanban', done.key, [open, row.kestrel], has)).toBe(done.key);
    // One that's gone altogether: the top session of a Kanban, else its top card.
    expect(selected('kanban', 'todo:gone', [open, row.kestrel], has)).toBe(row.kestrel.key);
    expect(selected('todo', 'todo:gone', [open], has)).toBe(open.key);
    // Landing on a non-session Kanban history stop prefers a non-agent row over an agent fallback.
    expect(selected('kanban', null, [row.kestrel, open], { ...has, preferNonAgent: true })).toBe(open.key);
  });

  it('keeps a PR that left the list in the panel, as one you merge does', () => {
    expect(selected('prs', merged.key, [pr], { prRows: [pr, merged] })).toBe(merged.key);
    expect(selected('prs', 'pr:gone', [pr], { prRows: [pr, merged] })).toBe(pr.key);
  });

  it('doesn’t take a todo or a PR by its key in another view', () => {
    expect(selected('sessions', done.key, [row.kestrel], { todoItems: [done], prRows: [pr] })).toBe(row.kestrel.key);
    expect(selected('sessions', pr.key, [row.kestrel], { todoItems: [done], prRows: [pr] })).toBe(row.kestrel.key);
  });

  it('follows a bot when a new session takes over or drops briefly to a stand-in', () => {
    const devopsBot = fx.bot({ id: 'b-devops', slug: 'devops', name: 'DevOps', n: 24, worktree: app.id });
    const s23 = fx.session({ key: 'claude:work:s23', bot: { id: 'b-devops', slug: 'devops', name: 'DevOps', n: 23, current: true } });
    const s23Archived = fx.session({ key: 'claude:work:s23', archived: true, bot: { id: 'b-devops', slug: 'devops', name: 'DevOps', n: 23, current: false } });
    const s24 = fx.session({ key: 'claude:work2:s24', bot: { id: 'b-devops', slug: 'devops', name: 'DevOps', n: 24, current: true } });
    const sec = fx.session({ key: 'claude:work2:sec18', bot: { id: 'b-sec', slug: 'sec', name: 'Security', n: 18, current: true } });
    const row23 = sessionItemOf({ lane: app, session: s23 });
    const row23Archived = sessionItemOf({ lane: app, session: s23Archived });
    const row24 = sessionItemOf({ lane: app, session: s24 });
    const rowSec = sessionItemOf({ lane: app, session: sec });
    const standInRow = sessionItemOf({ lane: app, session: standIn(devopsBot, app, 1000) });

    // Identifies a bot's live current row and stand-in, never an archived earlier session.
    expect(selectedBotId(row23)).toBe('b-devops');
    expect(selectedBotId(standInRow)).toBe('b-devops');
    expect(selectedBotId(row23Archived)).toBeNull();
    expect(selectedBotId(row.kestrel)).toBeNull();

    // During the retirement gap (s23 archived, s24 not yet on the board), stays on the bot's
    // stand-in (even if hidden from `visible` in active-bots mode) instead of jumping to another
    // bot in the same worktree or to hydrated archived s23.
    expect(
      selected('sessions', row23.key, [row.atlas, rowSec], {
        activeSessions: [row.atlas, standInRow, rowSec],
        archivedSelected: row23Archived,
        followedBotId: 'b-devops',
      }),
    ).toBe(standInRow.key);

    // Once s24 arrives (whether from stand-in or directly from s23), follows to s24 even when
    // another bot in the same worktree sits ahead of it or Done & Archived lists s23.
    expect(
      selected('sessions', standInRow.key, [row.atlas, rowSec, row24], {
        activeSessions: [row.atlas, rowSec, row24],
        followedBotId: 'b-devops',
      }),
    ).toBe(row24.key);
    expect(
      selected('sessions', row23.key, [row.atlas, rowSec, row24, row23Archived], {
        activeSessions: [row.atlas, rowSec, row24],
        archivedSelected: row23Archived,
        followedBotId: 'b-devops',
      }),
    ).toBe(row24.key);

    // A stand-in key (e.g. persisted across reload) follows to the bot's live session on its own.
    expect(selected('sessions', standInRow.key, [rowSec, row24])).toBe(row24.key);

    // An in-flight manual Move still holds the source session until its copy takes over.
    expect(
      selected('sessions', row23.key, [rowSec, row24], {
        held: row23,
        followedBotId: 'b-devops',
      }),
    ).toBe(row23.key);

    // Opening an earlier archived session directly (no `followedBotId`) stays on it and never
    // redirects back to the bot's current session.
    expect(
      selected('sessions', row23Archived.key, [rowSec, row24], {
        activeSessions: [rowSec, row24],
        archivedSelected: row23Archived,
      }),
    ).toBe(row23Archived.key);
    expect(selected('sessions', row23Archived.key, [rowSec, row24, row23Archived])).toBe(row23Archived.key);
  });
});

describe('the session whose conversation the panel shows', () => {
  const on = (over: Partial<ShownSessionOn> = {}): ShownSessionOn => ({ scheduleSession: null, drilled: false, selected: null, canvasSel: null, ...over });

  it('is the session selected in Sessions, and none for a worktree’s heading', () => {
    expect(shownSessionOf('sessions', on({ selected: row.kestrel }))).toBe(kestrel.key);
    expect(shownSessionOf('sessions', on({ selected: head(app) }))).toBeNull();
    // A PR in its panel's place doesn't take it out of Sessions' history.
    expect(shownSessionOf('sessions', on({ selected: row.kestrel, drilled: true }))).toBe(kestrel.key);
  });

  it('is a Kanban’s session card, unless a PR or a worktree shows in its panel’s place', () => {
    expect(shownSessionOf('kanban', on({ selected: row.kestrel }))).toBe(kestrel.key);
    expect(shownSessionOf('kanban', on({ selected: row.kestrel, drilled: true }))).toBeNull();
    expect(shownSessionOf('kanban', on({ selected: open }))).toBeNull();
  });

  it('is the one selected under a schedule, whatever is selected elsewhere', () => {
    expect(shownSessionOf('schedules', on({ scheduleSession: atlas.key, selected: row.kestrel }))).toBe(atlas.key);
    expect(shownSessionOf('schedules', on({ selected: row.kestrel }))).toBeNull();
  });

  it('is the canvas’s selected card when that’s a session', () => {
    expect(shownSessionOf('canvas', on({ canvasSel: { ref: 'session', key: kestrel.key } }))).toBe(kestrel.key);
    expect(shownSessionOf('canvas', on({ canvasSel: { ref: 'todo', key: 't1' }, selected: row.kestrel }))).toBeNull();
  });

  it('is none in PRs and Todo: a session their panels list shows in the peek', () => {
    expect([shownSessionOf('prs', on({ selected: pr })), shownSessionOf('todo', on({ selected: open }))]).toEqual([null, null]);
  });
});

describe('the panel on the right', () => {
  const on = (over: Partial<PanelOn> = {}): PanelOn => ({ boardless: false, scheduleSession: false, canvasKind: null, selectedKind: undefined, ...over });

  it('selects nothing in Dashboards, which lists no rows, whatever was selected in another view', () => {
    // The session selected in Sessions is still among the active ones: Dashboards' keys don't act on it.
    expect(selected('sessions', row.kestrel.key, [], { activeSessions: [row.kestrel] })).toBe(row.kestrel.key);
    expect(selected('dashboards', row.kestrel.key, [], { activeSessions: [row.kestrel] })).toBeNull();
  });

  it('selects nothing on the canvas, whose cards have a selection of their own', () => {
    // Nor do the canvas's: ⇧⌘E there with no card selected doesn't mark the session done.
    expect(selected('canvas', row.kestrel.key, [], { activeSessions: [row.kestrel] })).toBeNull();
  });

  it('is each view’s own with nothing selected', () => {
    expect(VIEWS.map((v) => [v.id, panelKindOf(v.id, on())])).toEqual([
      ['queue', 'session'],
      ['sessions', 'lane'],
      ['prs', 'pr'],
      ['todo', 'todo'],
      ['schedules', 'schedule'],
      ['kanban', 'todo'],
      ['canvas', 'session'],
      ['dashboards', null],
      ['team', null],
    ]);
  });

  it('is a session’s in Sessions and on a Kanban when a session is selected, a worktree’s for a heading', () => {
    expect(panelKindOf('sessions', on({ selectedKind: 'agent' }))).toBe('session');
    expect(panelKindOf('sessions', on({ selectedKind: 'lane' }))).toBe('lane');
    expect(panelKindOf('kanban', on({ selectedKind: 'agent' }))).toBe('session');
    expect(panelKindOf('kanban', on({ selectedKind: 'todo' }))).toBe('todo');
  });

  it('is the session’s under a schedule once one is selected there', () => {
    expect(panelKindOf('schedules', on({ scheduleSession: true }))).toBe('session');
  });

  it('is the selected card’s on the canvas, including schedules, and hides when explicitly collapsed', () => {
    expect((['lane', 'session', 'todo', 'pr', 'schedule'] as const).map((canvasKind) => panelKindOf('canvas', on({ canvasKind })))).toEqual(['lane', 'session', 'todo', 'pr', 'schedule']);
    expect([panelKindOf('canvas', on({ boardPanelHidden: true, canvasKind: 'session' })), panelKindOf('kanban', on({ boardPanelHidden: true, selectedKind: 'agent' }))]).toEqual([null, null]);
  });

  it('is none in the Board view with no board to show', () => {
    expect([panelKindOf('kanban', on({ boardless: true })), panelKindOf('canvas', on({ boardless: true, canvasKind: 'todo' }))]).toEqual([null, null]);
  });

  it('never maximizes a Board view when panelMax is persisted from Sessions', () => {
    const maxed = { panelMax: true, prPanelMax: false, pickedSessions: 0, pickedPrs: 0, selectedKind: undefined };
    expect(panelMaxed('sessions', 'session', maxed)).toBe(true);
    expect(panelMaxed('canvas', 'session', maxed)).toBe(false);
    expect(panelMaxed('kanban', 'session', maxed)).toBe(false);
    expect(panelMaxed('schedules', 'session', maxed)).toBe(false);
    expect(panelMaxed('prs', 'pr', { ...maxed, prPanelMax: true, selectedKind: 'pr' })).toBe(true);
  });
});
