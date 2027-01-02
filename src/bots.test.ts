import { describe, expect, it } from 'vitest';
import { archivedBotRows, botOfItem, botOfSession, canBecomeBot, botUnsaved, botActive, botBadge, botFaces, botMenu, botPin, botOfStandIn, botsListedRows, idleBots, botOrderAfter, botPicked, botPlaces, botRowTarget, canAttachToBot, helperBotId, NO_PICKS, openPrsBySession, picksMade, picksSaved, picksShown, placeFor, botRows, botsIn, deleteShown, deleteWords, earlierSession, endedWords, isStandIn, noSessionWords, pausedWords, standIn, standInBotPrs, underBotMenu, unlistedUnderBots, wakeWords } from './bots';
import { sessionDesktopItem, sessionPin } from './menus/shared';
import { ALL_PROJECTS } from './quick';
import { board, devicesView, lane, prItem, session } from './testing/fixtures';
import type { BotItem, ScheduleItem, Session } from './types';
import type { SessionItem } from './ui/SessionsView';

import { linkedSessions } from './devices';
import { helperPlaces } from './ui/BotDialog';

const NOW = 1_800_000_000_000;

function bot(id: string, over: Partial<BotItem> = {}): BotItem {
  return { id, slug: id, name: `Bot ${id}`, prompt: 'Keep watch.', folder: '', account: '', freshAfter: '1d', paused: false, may: { send: true, start: true, wake: false }, createdAt: 0, updatedAt: 0, n: 0, waiting: 0, triggers: [], past: [], runs: [], notes: '/n.md', ...over };
}

describe('what Bot settings would save', () => {
  it('is a change to its settings, but an emoji picked for it as they opened, or to its watch or picture', () => {
    const b = bot('ops', { emoji: undefined });
    const none = { autoEmoji: false, watch: false, picture: false };
    expect(botUnsaved(b, botOfItem(b), none)).toBe(false);
    expect(botUnsaved(b, { ...botOfItem(b), paused: true }, none)).toBe(true);
    // An emoji picked for one with none isn't yours to save; one you chose is.
    expect(botUnsaved(b, { ...botOfItem(b), emoji: '🛡️' }, { ...none, autoEmoji: true })).toBe(false);
    expect(botUnsaved(b, { ...botOfItem(b), emoji: '🛡️' }, none)).toBe(true);
    // What it keeps watch over is held apart from its settings, and so is a picture drawn there.
    expect(botUnsaved(b, botOfItem(b), { ...none, watch: true })).toBe(true);
    expect(botUnsaved(b, { ...botOfItem(b), drawn: 5 }, { ...none, picture: true })).toBe(true);
    expect(botUnsaved(b, botOfItem(b), { ...none, picture: true })).toBe(false);
  });
});

describe('bots on linked machines', () => {
  it('never uses a local chat as a remote bot’s stand-in when that machine is filtered out', () => {
    const remote = bot('@mini:watch');
    const here = [lane({ startsChats: true })];
    expect(botRows([remote], [], here, NOW)).toEqual([]);
    expect(botRowTarget(remote, here)).toBeNull();
  });

  it('shows a moved bot’s reporting helpers under the new session and leaves other sessions alone', () => {
    const view = devicesView({ bots: [bot('@mini:watch', { session: '@mini:new', carried: ['child'] })] });
    const child = session({ key: 'child', helper: { parent: 'old', report: true } });
    const here = board({ lanes: [lane({ sessions: [child, { ...child, key: 'other' }] })] });
    const projected = linkedSessions(here, view, []);
    expect(projected.board?.lanes[0].sessions.map((s) => s.helper?.parent)).toEqual(['@mini:new', 'old']);
    expect(child.helper?.parent).toBe('old');
  });

  it('preserves the selected worker even when it is no longer in the device list', () => {
    const item = bot('watch', { helperDevice: 'missing-device' });
    expect(botOfItem(item).helperDevice).toBe('missing-device');
    expect(helperPlaces(devicesView(), item.helperDevice).map((o) => o.id)).toEqual(['', 'auto', 'missing-device']);
  });

  it('keeps names separate, follows the current bot on either machine without counting its helpers twice', () => {
    const view = devicesView({ bots: [bot('@mini:watch', { slug: 'watch', session: '@mini:parent' })] });
    const h = (key: string, machine: string) => session({ key, status: 'working', delegation: 'launch', helper: { parent: `@${machine}:bot:watch`, report: true } });
    const here = board({ bots: [bot('watch', { session: 'new' })], lanes: [lane({ sessions: [session({ key: 'new', waitingHelpers: { working: 1, waiting: 0, since: 9 } }), h('local', 'mini')] })] });
    const mini = lane({ id: '@mini:/app', device: { short: 'mini', name: 'Mini', color: 'teal', online: true, lastSeen: null },
      sessions: [session({ key: '@mini:parent', waitingHelpers: { working: 1, waiting: 0, since: 7 } }), h('@mini:remote', view.me.short)] });
    const both = linkedSessions(here, view, [mini]);
    expect(both.board?.bots?.map((b) => b.id)).toEqual(['watch', '@mini:watch']);
    expect(both.board?.lanes[0].sessions[1].helper?.parent).toBe('@mini:parent');
    expect(both.deviceLanes[0].sessions[1].helper?.parent).toBe('new');
    expect(both.board?.lanes[0].sessions[0].waitingHelpers?.working).toBe(1);
    expect(both.deviceLanes[0].sessions[0].waitingHelpers?.working).toBe(1);
    expect(here.lanes[0].sessions[1].helper?.parent).toBe('@mini:bot:watch');
  });
});

describe('the open PRs a session’s row shows', () => {
  it('has the ones the Mac a session runs on says it worked on, once each, and none that ended', () => {
    // A session on the Mac mini opened #12 there, and #11 before it, which has merged: only that
    // Mac's records link it to them (the devices view's `prSessions`, keyed in lowercase), under
    // its own worktree and the one it worked in.
    const open = prItem({ repoSlug: 'Northwind/App', number: 12, sessions: [{ key: 'here', lane: '/app' }] });
    const merged = prItem({ repoSlug: 'Northwind/App', number: 11, state: 'merged', sessions: [] });
    const elsewhere = {
      'northwind/app#12': [{ key: '@mini:k', lane: '@mini:/app/fix', primary: 'opened' as const }, { key: '@mini:k', lane: '@mini:/app' }],
      'northwind/app#11': [{ key: '@mini:k', lane: '@mini:/app' }],
    };
    const byKey = openPrsBySession([open, merged], [], [], [], elsewhere);
    expect(byKey.get('@mini:k')?.map((p) => p.number)).toEqual([12]);
    expect(byKey.get('here')?.map((p) => p.number)).toEqual([12]);
    expect(openPrsBySession([open, merged], [], []).get('@mini:k')).toBeUndefined();
  });
});

describe('the bots a view lists', () => {
  it('lists a project’s under it and every one under All projects, by name', () => {
    const bots = [bot('b', { name: 'Zed', project: 'Northwind' }), bot('a', { name: 'Atlas helper', project: 'Atlas' }), bot('c', { name: 'Chat bot' })];
    expect(botsIn(bots, ALL_PROJECTS).map((b) => b.id)).toEqual(['a', 'c', 'b']);
    expect(botsIn(bots, 'northwind').map((b) => b.id)).toEqual(['b']);
  });

  it('goes in your order, those it doesn’t name after them by name', () => {
    const bots = [bot('b', { name: 'Zed' }), bot('a', { name: 'Atlas' }), bot('c', { name: 'Chat' }), bot('d', { name: 'Dune' })];
    expect(botsIn(bots, ALL_PROJECTS, ['c', 'b']).map((b) => b.id)).toEqual(['c', 'b', 'a', 'd']);
    // A bot deleted since is nothing to the order.
    expect(botsIn(bots, ALL_PROJECTS, ['gone', 'd']).map((b) => b.id)).toEqual(['d', 'a', 'c', 'b']);
  });

  it('moves a bot’s row among the bots’, the bots another project lists keeping their places', () => {
    const l = lane({ id: '/r', path: '/r', sessions: [] });
    const own: SessionItem = { kind: 'agent', key: '/r::k', lane: l, session: session({ key: 'k', status: 'working', bot: { id: 'b', slug: 'b', name: 'B', n: 1, current: true } }) };
    // Atlas's bot sits between Northwind's by name, in no worktree the board has here.
    const bots = [bot('a', { name: 'a', project: 'Northwind', worktree: '/r' }), bot('atlas', { name: 'atlas', project: 'Atlas' }), bot('b', { name: 'b', project: 'Northwind', worktree: '/r' }), bot('c', { name: 'c', project: 'Northwind', worktree: '/r' })];
    const rows = (order: string[], current = 'Northwind') => botRows(botsIn(bots, current, order), [own], [l], NOW);
    // Its live session's row, by its session's key, to the top; a stand-in's by the bot's key.
    expect(botOrderAfter([], bots, rows([]), 'k', 0)).toEqual(['b', 'atlas', 'a', 'c']);
    expect(botOrderAfter([], bots, rows([]), 'bot:a', 3)).toEqual(['b', 'atlas', 'c', 'a']);
    // With nothing saved, a bot this project doesn't list keeps its place among them all: All
    // projects then lists c, atlas, a, b, as it listed a, atlas, b, c before.
    expect(botOrderAfter([], bots, rows([]), 'bot:c', 0)).toEqual(['c', 'atlas', 'a', 'b']);
    // And so with an order saved, which a bot made since isn't in yet.
    const saved = ['c', 'atlas', 'a'];
    expect(botOrderAfter(saved, bots, rows(saved), 'bot:a', 0)).toEqual(['a', 'atlas', 'c', 'b']);
    // Dropped where it was, or not a bot's row, nothing moves.
    expect(botOrderAfter(['a', 'b', 'c'], bots, rows(['a', 'b', 'c']), 'k', 1)).toBeNull();
    expect(botOrderAfter([], bots, rows([]), 'other', 0)).toBeNull();
  });

  it('is its session’s row where the board lists it, else a stand-in in its worktree that’s no session', () => {
    const l = lane({ id: '/r', path: '/r', sessions: [] });
    const own: SessionItem = { kind: 'agent', key: '/r::k', lane: l, session: session({ key: 'k', status: 'working', bot: { id: 'b-1', slug: 's', name: 'S', n: 2, current: true } }) };
    const rows = botRows([bot('b-1', { worktree: '/r' }), bot('b-2', { worktree: '/r', nextAt: NOW + 3_600_000 })], [own], [l], NOW);
    expect(rows.map((r) => r.key)).toEqual(['/r::k', '/r::bot:b-2']);
    const stand = rows[1].session;
    expect(isStandIn(stand) && !isStandIn(own.session)).toBe(true);
    expect(stand.status).toBe('stopped');
    expect(stand.detail).toBe(noSessionWords(bot('b-2', { nextAt: NOW + 3_600_000 }), NOW));
    expect(botOfStandIn([bot('b-2')], stand.key)?.id).toBe('b-2');
    // An earlier session of its, or one in a worktree the board doesn't have, isn't its row.
    const earlier: SessionItem = { ...own, session: { ...own.session, bot: { ...own.session.bot!, current: false } } };
    expect(botRows([bot('b-1', { worktree: '/gone' })], [earlier], [l], NOW)).toEqual([]);
  });

  it('finds a bot’s row target for revealing: its live session, or its stand-in when it has none', () => {
    const live = session({ key: 'k-live', status: 'working', bot: { id: 'b-1', slug: 'sec', name: 'Sec', n: 2, current: true } });
    const visiting = session({ key: 'k-live', status: 'working', visitor: 'Northwind / app', bot: { id: 'b-1', slug: 'sec', name: 'Sec', n: 2, current: true } });
    const archived = session({ key: 'k-old', archived: true, bot: { id: 'b-2', slug: 'rel', name: 'Rel', n: 1, current: true } });
    const orch = session({ key: 'k-orch', status: 'idle', bot: { id: 'b-3', slug: 'watch', name: 'Watch', n: 1, current: true }, orchestrator: { schedule: 's-watch', project: 'Atlas', paused: false } });
    const visited = lane({ id: '/visited', path: '/visited', project: 'Northwind', sessions: [visiting] });
    const work = lane({ id: '/r', path: '/r', project: 'Northwind', sessions: [live, archived] });
    const chats = lane({ id: '/chats', path: '/chats', project: '', startsChats: true, sessions: [orch] });
    // A visiting copy ordered ahead of the home worktree is skipped, matching `sessionItemsOf`.
    expect(botRowTarget(bot('b-1', { project: 'Northwind', worktree: '/r', session: 'k-live' }), [visited, work, chats])).toEqual({ key: '/r::k-live', laneId: '/r', project: 'Northwind' });
    expect(botRowTarget(bot('b-2', { project: 'Northwind', worktree: '/r' }), [visited, work, chats])).toEqual({ key: '/r::bot:b-2', laneId: '/r', project: 'Northwind' });
    expect(botRowTarget(bot('b-chat'), [visited, work, chats])).toEqual({ key: '/chats::bot:b-chat', laneId: '/chats', project: ALL_PROJECTS });
    expect(botRowTarget(bot('b-3'), [visited, work, chats])).toEqual({ key: '/chats::k-orch', laneId: '/chats', project: 'Atlas' });
    expect(botRowTarget(bot('b-gone', { worktree: '/missing' }), [visited, work, chats])).toBeNull();
  });

  it('says under its empty conversation what wakes it next', () => {
    expect(wakeWords(bot('x', { waiting: 2, nextAt: NOW + 3_600_000 }), NOW)).toBe('2 messages wait for it.');
    expect(wakeWords(bot('x', { paused: true, nextAt: NOW + 3_600_000, triggers: ['s-1'] }), NOW)).toBe('It’s paused: only what you write wakes it.');
    expect(wakeWords(bot('x', { paused: true, waiting: 3 }), NOW)).toBe('3 messages wait until it’s resumed.');
    expect(wakeWords(bot('x', { nextAt: NOW + 3_600_000, triggers: ['s-1'] }), NOW)).toMatch(/^Its schedules wake it /);
    expect(wakeWords(bot('x', { triggers: ['s-1'] }), NOW)).toBe('Its schedules wake it when they say.');
    expect(wakeWords(bot('x', {}), NOW)).toMatch(/^Nothing wakes it yet/);
  });

  it('says what wakes one with no session next', () => {
    expect(noSessionWords(bot('x', { paused: true }), NOW)).toBe('Paused · writing to it starts a session');
    expect(noSessionWords(bot('x', { paused: true, waiting: 1 }), NOW)).toBe('Paused · 1 message waits');
    // Under its name while it has a session.
    expect([pausedWords(bot('x')), pausedWords(bot('x', { waiting: 2 }))]).toEqual(['Paused', 'Paused · 2 messages wait']);
    expect(noSessionWords(bot('x', { waiting: 2 }), NOW)).toBe('No session · 2 messages wait');
    expect(noSessionWords(bot('x', { starting: true }), NOW)).toBe('Its session is starting');
    expect(noSessionWords(bot('x', { triggers: ['s-1'] }), NOW)).toBe('No session · wakes when its schedules say');
    expect(noSessionWords(bot('x'), NOW)).toBe('No session · writing to it starts one');
    // It wears its bot's face, as the engine gives it: its emoji, or its picture once drawn.
    expect(standIn(bot('x', { emoji: '🚀', face: { emoji: '🚀', name: 'x' } }), lane({ id: '/r', path: '/r' }), NOW).emblem?.emoji).toBe('🚀');
    expect(standIn(bot('x', { emoji: '🚀', face: { emoji: '🚀', picture: 'rocket.png', name: 'x' } }), lane({ id: '/r', path: '/r' }), NOW).emblem?.picture).toBe('rocket.png');
    expect(standIn(bot('x', {}), lane({ id: '/r', path: '/r' }), NOW).emblem).toBeUndefined();
  });
});

describe('the bots listed under Bots', () => {
  const l = lane({ id: '/r', path: '/r', sessions: [] });
  const row = (key: string, over: Partial<Session>): SessionItem => ({ kind: 'agent', key: `/r::${key}`, lane: l, session: session({ key, status: 'idle', ...over }) });
  const botRow = (key: string, over: Partial<Session> = {}) => row(key, { bot: { id: key, slug: key, name: key, n: 1, current: true }, ...over });

  it('says at a bot’s corner the most urgent of what it and its helpers stand at', () => {
    expect(botBadge({ status: 'idle' })).toBe('idle');
    expect(botBadge({ status: 'working' })).toBe('working');
    expect(botBadge({ status: 'unread' }, [{ status: 'working' }])).toBe('unread');
    // A helper that asks you, or a reporting one it waits on that does, makes it need you.
    expect(botBadge({ status: 'idle' }, [{ status: 'working' }, { status: 'needs' }])).toBe('needs');
    expect(botBadge({ status: 'idle', waitingHelpers: { working: 0, waiting: 1, since: 0 } })).toBe('needs');
    // Waiting on helpers at work is working; a stand-in keeps its own status.
    expect(botBadge({ status: 'idle', waitingHelpers: { working: 2, waiting: 0, since: 0 } })).toBe('working');
    expect(botBadge({ status: 'stopped' })).toBe('stopped');
    // As Sessions lists them: one set aside for its side conversation, or with its reply waiting
    // on Jev's read, is with what's working.
    expect(botBadge({ status: 'needs', aside: 1 })).toBe('working');
    expect(botBadge({ status: 'idle' }, [{ status: 'unread', reading: 1 }])).toBe('working');
    // A snoozed one waits on nobody.
    expect(botBadge({ status: 'needs', snoozedUntil: 1 })).toBe('idle');
    expect(botActive({ status: 'unread', snoozedUntil: 1 })).toBe(false);
  });

  it('keeps a listening bot listed between turns and counts it as idle only after it stops', () => {
    const listening = botRow('notes', { listening: true });
    const quiet = botRow('quiet');
    const rows = [listening, quiet];
    const under = () => undefined;
    expect(botsListedRows(rows, under, 'active')).toEqual([listening]);
    expect(idleBots(rows, under)).toEqual([quiet]);
    expect(botBadge(listening.session)).toBe('listening');
    expect(botBadge({ status: 'working', listening: true })).toBe('listening');
    expect(botBadge(listening.session, [{ status: 'needs' }])).toBe('needs');
    expect(botBadge(listening.session, [{ status: 'unread' }])).toBe('unread');
    expect(botBadge({ status: 'error', listening: true })).toBe('needs');
    listening.session.listening = false;
    expect(botsListedRows(rows, under, 'active')).toEqual([]);
    expect(idleBots(rows, under)).toEqual(rows);
  });

  it('lists the active bots’ rows, or every one, and an orchestrator’s session either way', () => {
    const quiet = botRow('quiet');
    const busy = botRow('busy', { status: 'working' });
    const asking = botRow('asking');
    // An orchestrator's session is no bot's.
    const orchestrator = row('orch', {});
    const under = (key: string) => (key === 'asking' ? [row('helper', { status: 'needs' })] : undefined);
    const rows = [quiet, busy, asking, orchestrator];
    expect(botsListedRows(rows, under, 'active').map((r) => r.session.key)).toEqual(['busy', 'asking', 'orch']);
    expect(botsListedRows(rows, under, 'all').map((r) => r.session.key)).toEqual(['quiet', 'busy', 'asking', 'orch']);
    expect(botActive(quiet.session)).toBe(false);
    // While a search is on every bot is listed, so a helper it finds under an idle one shows.
    expect(botsListedRows(rows, under, 'active', true).map((r) => r.session.key)).toEqual(['quiet', 'busy', 'asking', 'orch']);
    // An idle one the panel shows, picked in the sidebar, is listed while it does.
    expect(botsListedRows(rows, under, 'active', false, 'quiet').map((r) => r.session.key)).toEqual(['quiet', 'busy', 'asking', 'orch']);
    // The link on the heading shows or hides the rest: the idle bots alone, never an orchestrator.
    expect(idleBots(rows, under).map((r) => r.session.key)).toEqual(['quiet']);
  });

  it('shows every bot’s face once, and none for a session that’s no bot’s', () => {
    const own = botRow('a');
    // An orchestrator's session whose bot keeps watch from another project, and a second row of a bot.
    const watching = botRow('w');
    const again = { ...botRow('a'), key: '/r::a-again' };
    expect(botFaces([own, row('orch', {}), watching, again]).map((r) => r.key)).toEqual([own.key, watching.key]);
  });

  it('moves a bot among the ones listed, those not listed keeping their places in your order', () => {
    const bots = [bot('idle', { name: 'Idle', worktree: '/r' }), bot('a', { name: 'A', worktree: '/r' }), bot('b', { name: 'B', worktree: '/r' })];
    const listed = [botRow('a'), botRow('b')].map((r) => ({ ...r, session: { ...r.session, bot: { ...r.session.bot!, id: r.session.key } } }));
    // A dropped below B among the two listed: the idle one, out of sight, keeps its first place.
    expect(botOrderAfter(['idle', 'a', 'b'], bots, listed, listed[0].session.key, 2)).toEqual(['idle', 'b', 'a']);
  });
});

describe('the helpers a bot’s session may list that Sessions lists nowhere', () => {
  const l = lane({ id: '/r', path: '/r', sessions: [] });
  const row = (key: string, over: Partial<SessionItem['session']> = {}): SessionItem => ({ kind: 'agent', key: `/r::${key}`, lane: l, session: session({ key, ...over }) });

  it('goes round no loop of sessions that name each other', () => {
    const c = row('c', { helper: { parent: 'd', report: true } });
    const d = row('d', { helper: { parent: 'c', report: true } });
    expect(unlistedUnderBots([c, d], [row('started')])).toEqual([c, d]);
  });

  it('takes them by its own helpers, not by a session Sessions lists', () => {
    // Those Sessions lists nowhere: its own at work and theirs, and one of a session it started that
    // the filters leave out, with that one's own.
    const own = row('own', { status: 'working', helper: { parent: 'bot', report: true } });
    const ownsOwn = row('owns-own', { status: 'working', helper: { parent: 'own', report: true } });
    const filtered = row('filtered', { status: 'working', helper: { parent: 'started', report: true } });
    const filteredsOwn = row('filtereds-own', { status: 'working', helper: { parent: 'filtered', report: true } });
    const listed = [row('started', { origin: { key: 'bot', how: 'started' } })];
    expect(unlistedUnderBots([own, ownsOwn, filtered, filteredsOwn], listed).map((r) => r.session.key)).toEqual(['own', 'owns-own']);
    expect(unlistedUnderBots([own, filtered], []).map((r) => r.session.key)).toEqual(['own', 'filtered']);
  });
});

describe('a bot’s earlier sessions', () => {
  it('says why each was taken over from', () => {
    expect(['stale', 'fresh', 'done', 'gone'].map((ended) => endedWords({ ended: ended as 'stale' }))).toEqual(['gone on long enough', 'started afresh', 'marked done', 'left the board']);
    expect(endedWords({ ended: 'stale', full: true })).toBe('grew past the context cap');
  });

  it('tells a helper an earlier one started, which works for the bot now', () => {
    const b = bot('b-1', { past: [{ key: 'old', n: 13, from: 0, to: 1, ended: 'stale' }] });
    expect(earlierSession([b], { origin: { key: 'old', how: 'started' } })).toEqual({ bot: b, n: 13 });
    expect(earlierSession([b], { origin: { key: 'old', how: 'fork' } })).toBeNull();
    expect(earlierSession([b], { origin: { key: 'new', how: 'started' } })).toBeNull();
  });
});

describe('deleting a bot', () => {
  it('says its session is marked done and its notes stay, and names the schedules that go with it', () => {
    const sched = (id: string, name: string) => ({ id, name }) as unknown as ScheduleItem;
    const schedules = [sched('s-1', 'Weekday sweep'), sched('s-2', 'Watch over Northwind'), sched('s-3', 'Other')];
    expect(deleteWords(bot('x', { session: 'claude:atlas:s1' }), schedules)).toBe('Its session is marked done once its turn is over, and its notes stay in its folder.');
    expect(deleteWords(bot('x'), schedules)).toBe('Its notes stay in its folder.');
    expect(deleteWords(bot('x', { triggers: ['s-1'] }), schedules)).toMatch(/The schedule that wakes it, “Weekday sweep”, is deleted with it\.$/);
    expect(deleteWords(bot('x', { triggers: ['s-1', 's-2'] }), schedules)).toMatch(/The 2 schedules that wake it, “Weekday sweep”, “Watch over Northwind”, are deleted with it\.$/);
    // Those this version can't read that wake it go too, and are named and asked about with the
    // rest (schedules/unread.rs); one whose id doesn't read is named alone.
    const unread = [
      { entry: 4, id: 's-9', name: 'Later', why: '', bot: 'x' },
      { entry: 6, why: '', bot: 'x' },
      { entry: 7, id: 's-8', name: 'Theirs', why: '', bot: 'y' },
    ];
    expect(deleteWords(bot('x', { triggers: ['s-1'] }), schedules, unread)).toMatch(/The 3 schedules that wake it, “Weekday sweep”, “Later”, “entry 6”, are deleted with it\.$/);
    expect(deleteShown(bot('x', { triggers: ['s-1'] }), schedules, unread)).toEqual(['s-1', 's-9']);
  });

  it('is offered last in its menu, where the window can ask', () => {
    const report = { info: () => {}, error: () => {} };
    const labels = (m: ReturnType<typeof botMenu>) => m.map((i) => (typeof i === 'string' ? i : 'label' in i ? i.label : '?'));
    expect(labels(botMenu(bot('x'), report, () => {}, () => {}))).toEqual(['Wake now', 'Pause bot', 'separator', 'Edit bot…', 'Delete bot…']);
    expect(labels(botMenu(bot('x'), report, () => {}))).not.toContain('Delete bot…');
  });

  it('has Talk where it can be talked with, on another Mac too, but not once it’s archived', () => {
    const report = { info: () => {}, error: () => {} };
    const labels = (m: ReturnType<typeof botMenu>) => m.map((i) => (typeof i === 'string' ? i : 'label' in i ? i.label : '?'));
    const call = { label: 'Talk', run: () => {} };
    expect(labels(botMenu(bot('x'), report, undefined, undefined, { call }))).toEqual(['Wake now', 'Talk', 'Pause bot']);
    expect(labels(botMenu(bot('@abc:x'), report, () => {}, undefined, { call }))).toEqual(['Talk', 'separator', 'Edit bot…']);
    for (const id of ['x', '@abc:x']) expect(labels(botMenu(bot(id, { archivedAt: 1 }), report, undefined, () => {}, { call }))).toEqual(['Delete bot…']);
  });

  it('pins it to the desktop, or takes it off once it’s there, and on its card shows it in Codealong', () => {
    const report = { info: () => {}, error: () => {} };
    const labels = (m: ReturnType<typeof botMenu>) => m.map((i) => (typeof i === 'string' ? i : 'label' in i ? i.label : '?'));
    expect(labels(botMenu(bot('x'), report, () => {}, () => {}, { desktop: new Set() }))).toEqual(['Wake now', 'Pause bot', 'separator', 'Edit bot…', 'Pin to desktop', 'Delete bot…']);
    // Its card's own menu: nothing to edit it in there.
    expect(labels(botMenu(bot('x'), report, undefined, undefined, { desktop: new Set(['bot:x']), show: () => {} }))).toEqual(['Wake now', 'Pause bot', 'separator', 'Show in Codealong', 'Remove from desktop']);
    expect(labels(botMenu(bot('x'), report, undefined, undefined, { desktop: new Set(['bot:x']), show: () => {}, snooze: { label: 'Snooze', items: [] } }))).toEqual(['Wake now', 'Snooze', 'Pause bot', 'separator', 'Show in Codealong', 'Remove from desktop']);
    // Another Mac's bot isn't on this one's board, which its card would read: its schedules alone.
    expect(labels(botMenu(bot('@abc:x'), report, () => {}, () => {}, { desktop: new Set(), archive: () => {} }))).toEqual(['Archive bot…', 'Edit bot…', 'Delete bot…']);
    expect(botPin({ id: '@abc:x' })).toBeNull();
    expect(botPin({ id: 'x' })).toEqual({ ref: 'bot', key: 'x' });
  });

  it('pins a bot’s session now as its bot, and one pinned as a session before still comes off as one', () => {
    const report = { info: () => {}, error: () => {} };
    const s = { key: 'claude:atlas:s1', visitor: null, bot: { id: 'x', slug: 'x', name: 'X', n: 1, current: true } } as unknown as Session;
    expect(sessionDesktopItem(s, new Set(), report).label).toBe('Pin to desktop');
    expect(sessionDesktopItem(s, new Set(['bot:x']), report).label).toBe('Remove from desktop');
    expect(sessionDesktopItem(s, new Set(['session:claude:atlas:s1']), report).label).toBe('Remove from desktop');
    // An earlier session of the bot's is pinned as itself.
    const earlier = { ...s, bot: { ...s.bot!, current: false } } as Session;
    expect(sessionDesktopItem(earlier, new Set(['bot:x']), report).label).toBe('Pin to desktop');
    // So is one on another Mac, whose bot this Mac's board doesn't have.
    expect(sessionPin({ ...s, key: '@abc:claude:atlas:s1' })).toEqual({ ref: 'session', key: '@abc:claude:atlas:s1' });
  });
});

describe('a bot’s box', () => {
  it('keeps two picks made before the board shows the first', () => {
    const b = bot('x', { account: 'claude', place: null });
    const first = botPicked(b, {}, { place: 'terminal' });
    const second = botPicked(b, { place: 'terminal' }, { account: 'codex', model: null, effort: null });
    expect([first.place, second.place, second.account]).toEqual(['terminal', 'terminal', 'codex']);
  });

  it('shows its picks until the board shows their last save, then what the board has, and drops them when a save fails', () => {
    const at = (updatedAt: number) => ({ updatedAt });
    let p = picksMade(NO_PICKS, at(100), { place: 'terminal' });
    p = picksMade(p, at(100), { account: 'codex' });
    expect(picksShown(p, at(100))).toEqual({ place: 'terminal', account: 'codex' });
    // The first save shows on the board while the second is still under way: both picks stay.
    p = picksSaved(p, 200);
    expect(picksShown(p, at(200))).toEqual({ place: 'terminal', account: 'codex' });
    p = picksSaved(p, 300);
    expect(picksShown(p, at(200))).toEqual({ place: 'terminal', account: 'codex' });
    // Once the board shows the last save, or a later change from its settings, it has the word.
    expect(picksShown(p, at(300))).toEqual({});
    expect(picksShown(p, at(400))).toEqual({});
    // A pick after that starts from the board's bot, not the picks it already shows.
    expect(picksMade(p, at(400), { effort: 'high' }).change).toEqual({ effort: 'high' });
    // A save that fails drops the picks, so the box shows the bot as it's saved.
    const failed = picksSaved(picksMade(NO_PICKS, at(100), { place: 'terminal' }), null);
    expect(picksShown(failed, at(100))).toEqual({});
  });

  it('runs a bot’s sessions out of sight when the account picked can’t start them where they run', () => {
    const accounts = [
      { name: 'claude', places: [{ place: 'background' as const, label: 'Background' }, { place: 'codealong' as const, label: 'Codealong' }] },
      { name: 'codex', places: [{ place: 'terminal' as const, label: 'Ghostty' }, { place: 'codex-app' as const, label: 'Codex app' }] },
    ];
    expect(placeFor('codex', 'codealong', accounts)).toBeNull();
    expect(placeFor('claude', 'codealong', accounts)).toBe('codealong');
    // Auto starts each session on an account that can, so any account's place stays.
    expect(placeFor('', 'codex-app', accounts)).toBe('codex-app');
    expect(placeFor('codex', null, accounts)).toBeNull();
  });

  it('keeps a routing group’s sessions, and Auto’s through one, to where its members start them', () => {
    const accounts = [
      { name: 'claude', places: [{ place: 'background' as const, label: 'Background' }, { place: 'codealong' as const, label: 'Codealong' }] },
      { name: 'codex', places: [{ place: 'terminal' as const, label: 'Ghostty' }, { place: 'codex-app' as const, label: 'Codex app' }] },
    ];
    const routing = { groups: [{ name: 'kestrel', strategy: 'usage', members: [{ account: 'claude' }] }, { name: 'any', strategy: 'usage', members: [] }], auto: '' };
    // Only an account outside the group starts in the Codex app: switching to the group leaves it.
    expect(placeFor('kestrel', 'codex-app', accounts, routing)).toBeNull();
    expect(placeFor('kestrel', 'codealong', accounts, routing)).toBe('codealong');
    expect(botPlaces({ account: 'kestrel', place: null }, accounts, routing).map((p) => p.id)).toEqual(['', 'background', 'codealong']);
    // A group that names no members starts on any account.
    expect(placeFor('any', 'codex-app', accounts, routing)).toBe('codex-app');
    // Auto goes through the group `[routing] auto` names, or any account without one.
    expect(placeFor('', 'codex-app', accounts, { ...routing, auto: 'kestrel' })).toBeNull();
    expect(botPlaces({ account: '', place: null }, accounts, { ...routing, auto: 'kestrel' }).map((p) => p.id)).toEqual(['', 'background', 'codealong']);
    expect(placeFor('', 'codex-app', accounts, routing)).toBe('codex-app');
  });

  it('offers out of sight and where its account starts sessions, any account’s on Auto, naming a place it has as its account does', () => {
    const accounts = [
      { name: 'claude', places: [{ place: 'background' as const, label: 'Background' }, { place: 'codealong' as const, label: 'Codealong' }] },
      { name: 'codex', places: [{ place: 'terminal' as const, label: 'Ghostty' }, { place: 'codex-app' as const, label: 'Codex app' }] },
    ];
    expect(botPlaces({ account: 'claude', place: null }, accounts).map((p) => p.id)).toEqual(['', 'background', 'codealong']);
    expect(botPlaces({ account: '', place: null }, accounts).map((p) => p.id)).toEqual(['', 'background', 'codealong', 'terminal', 'codex-app']);
    // One it has that its account doesn't offer stays, by the name an account gives it.
    expect(botPlaces({ account: 'claude', place: 'codex-app' }, accounts).slice(-1)).toEqual([{ id: 'codex-app', label: 'Codex app' }]);
  });
});

describe('putting an existing session under a bot', () => {
  it('filters eligible sessions and identifies which bot a helper is already under', () => {
    const local = lane({ id: '/r', project: 'Northwind' });
    const remote = lane({ id: '@mini:/r', device: { short: 'mini', name: 'Mini', color: 'teal', online: true, lastSeen: null } });
    expect(canAttachToBot(local, session())).toBe(true);
    expect(canAttachToBot(remote, session())).toBe(false);
    expect(canAttachToBot(local, session({ archived: true }))).toBe(false);
    expect(canAttachToBot(local, session({ visitor: 'Other' }))).toBe(false);
    expect(canAttachToBot(local, session({ headless: true }))).toBe(false);
    expect(canAttachToBot(local, session({ bot: { id: 'b-1', slug: 'sec', name: 'Sec', n: 1, current: true, paused: false } }))).toBe(false);

    const bots = [bot('b-1', { session: 'claude:c:bot1', attached: ['claude:c:att'] }), bot('b-2')];
    expect(helperBotId(bots, session({ key: 'claude:c:att' }))).toBe('b-1');
    expect(helperBotId(bots, session({ key: 'claude:c:h', helper: { parent: 'claude:c:bot1' } }))).toBe('b-1');
    expect(helperBotId(bots, session({ key: 'claude:c:h2', helper: { parent: 'bot:b-2' } }))).toBe('b-2');
    expect(helperBotId(bots, session({ key: 'claude:c:plain' }))).toBeUndefined();
  });

  it('starts a bot made of a session from it, its later sessions in the repo’s main checkout', () => {
    const at = (id: string, over = {}) => lane({ id, path: id, repo: 'app', project: 'Northwind', ...over });
    const [work, main, other] = [at('/app-checkout', { origin: 'worktree' }), at('/app', { origin: 'main' }), at('/api', { origin: 'main', repo: 'api' })];
    const s = session({ key: 'claude:c:1', title: 'Move checkout to the new API', account: 'work' });
    const made = botOfSession(s, work, [other, work, main]);
    expect([made.name, made.folder, made.account]).toEqual(['Move checkout to the new API', '/app', 'work']);
    expect(made.prompt).toContain('“Move checkout to the new API”');
    expect(botOfSession(s, work, [other, work]).folder).toBe('/app-checkout');
    // You wanted to hear from it first: so you do of its bot.
    expect([made.heard, botOfSession({ ...s, loud: { at: 1, kind: 'loud' } }, work, [main]).heard]).toEqual([undefined, 'loud']);
    expect(botOfSession(s, at('/chats', { startsChats: true }), [main]).folder).toBe('');
    // One that's yours alone, here.
    expect(canBecomeBot(work, s)).toBe(true);
    expect(canBecomeBot(work, session({ helper: { parent: 'claude:c:boss' } }))).toBe(false);
    expect(canBecomeBot(work, session({ helper: { parent: 'claude:c:boss', yours: true } }))).toBe(true);
    expect(canBecomeBot(work, session({ headless: true }))).toBe(false);
    // A reviewer you've written to still gets its PR's next round, and neither of these takes what's sent.
    expect(canBecomeBot(work, session({ helper: { pr: 'northwind/app#7', yours: true } }))).toBe(false);
    expect(canBecomeBot(work, session({ hostApp: { name: 'Atlas Desktop' } as Session['hostApp'] }))).toBe(false);
    expect(canBecomeBot(work, session({ movedTo: 'claude:work:copy' }))).toBe(false);
  });

  it('builds a single action for one bot and a project-first submenu for several, marking the current bot', () => {
    const l = lane({ id: '/r', project: 'Northwind' });
    const picked: string[] = [];
    const one = bot('b-sec', { name: 'Security', project: 'Northwind' });
    const single = underBotMenu(l, session({ key: 'claude:c:1' }), { bots: [one], run: (id) => picked.push(id) });
    expect(single && 'run' in single && single.label).toBe('Put under Security…');
    if (single && 'run' in single) single.run();
    expect(picked).toEqual(['b-sec']);
    // Already under the only bot: nothing else to offer.
    expect(underBotMenu(l, session({ key: 'claude:c:1', helper: { parent: 'bot:b-sec' } }), { bots: [one], run: () => {} })).toBeUndefined();

    // Several bots: this project's first, separator, then other projects; current bot checked & disabled.
    const other = bot('b-rel', { name: 'Release', project: 'Atlas' });
    const group = underBotMenu(l, session({ key: 'claude:c:1', helper: { parent: 'bot:b-sec' } }), { bots: [other, one], run: (id) => picked.push(id) });
    expect(group && 'items' in group && group.label).toBe('Put under bot');
    const items = group && 'items' in group ? group.items : [];
    expect(items.map((i) => (i === 'separator' ? '-' : `${i.label}:${'checked' in i && i.checked ? 'on' : 'off'}:${'enabled' in i && i.enabled === false ? 'dis' : 'en'}`))).toEqual([
      'Security:on:dis',
      '-',
      'Release:off:en',
    ]);
  });

  it('finds open PRs from helpers attached to a stand-in bot or started by its earlier sessions even after archived sessions leave lanes', () => {
    const attached = session({ key: 'claude:c:h1', helper: { parent: 'bot:b-sec' } });
    const nested = session({ key: 'claude:c:h2', helper: { parent: 'claude:c:h1' } });
    // Published lanes omit archived sessions (`ArchivedIndex::extract`); `bot.past` still holds `claude:c:old-bot`.
    const fromPast = session({ key: 'claude:c:h3', helper: { parent: 'claude:c:old-bot' } });
    // First session archived before a successor starts: `session` is empty, `past` is empty, key lives in `kept`.
    const fromKept = session({ key: 'claude:c:h4', helper: { parent: 'claude:c:kept-bot' } });
    const review = session({ key: 'claude:c:rev', helper: { parent: 'bot:b-sec', pr: 'o/r#9' } });
    const lanes = [lane({ id: '/r', sessions: [attached, nested, fromPast, fromKept, review] })];
    const prs = [
      prItem({ number: 1, state: 'open', sessions: [{ key: 'claude:c:h1', lane: '/r' }] }),
      prItem({ number: 2, state: 'draft', sessions: [{ key: 'claude:c:h2', lane: '/r' }] }),
      prItem({ number: 3, state: 'approved', sessions: [{ key: 'claude:c:h3', lane: '/r' }] }),
      prItem({ number: 4, state: 'merged', sessions: [{ key: 'claude:c:h1', lane: '/r' }] }),
      prItem({ number: 5, state: 'open', sessions: [{ key: 'claude:c:h4', lane: '/r' }] }),
      prItem({ number: 9, state: 'open', sessions: [{ key: 'claude:c:rev', lane: '/r' }] }),
    ];
    const secBot = bot('b-sec', { past: [{ key: 'claude:c:old-bot', n: 1, from: 0, to: 100, ended: 'fresh' }] });
    expect(standInBotPrs(prs, lanes, secBot).map((p) => p.number)).toEqual([1, 2, 3]);
    const keptOnlyBot = bot('b-kept', { kept: 'claude:c:kept-bot', past: [] });
    expect(standInBotPrs(prs, lanes, keptOnlyBot).map((p) => p.number)).toEqual([5]);
    expect(standInBotPrs(prs, lanes, bot('b-other'))).toEqual([]);
  });
});

describe('archived bots in Sessions', () => {
  const lanes = [lane({ id: '/r', startsChats: true, sessions: [] })];
  const b = bot('b-1', { name: 'Atlas', slug: 'maps', archivedAt: NOW, worktree: '/r' });
  it('leaves the sidebar and idle count, and is listed separately when requested or found', () => {
    expect(botRows([b], [], lanes, NOW)).toEqual([]);
    expect(archivedBotRows([b], lanes, NOW, false, '')).toEqual([]);
    const [row] = archivedBotRows([b], lanes, NOW, true, '');
    expect(row.key).toBe('/r::bot:b-1');
    expect(row.archivedBot).toBe(b);
    expect(row.session.headline).toBe('Archived');
    for (const q of ['ATLAS', 'bot:maps']) expect(archivedBotRows([b], lanes, NOW, false, q)).toEqual([row]);
    expect(archivedBotRows([b], lanes, NOW, true, 'other')).toEqual([]);
    expect(archivedBotRows([{ ...b, worktree: '/gone' }], lanes, NOW, true, '')).toHaveLength(1);
    expect(archivedBotRows([{ ...b, session: 'working' }], lanes, NOW, true, '')).toEqual([]);
  });

  it('keeps Restore in the header, with no wake, pause or edit in the menu', () => {
    const noop = () => {};
    expect(botMenu(b, { info: noop, error: noop }, noop, noop, { archive: noop })).toEqual([{ label: 'Delete bot…', run: noop }]);
  });
});
