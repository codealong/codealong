import { describe, expect, it } from 'vitest';
import type { BotItem, Session } from './types';
import { arrowhead, cameLines, cameLineWords, cameOf, cameTree, kinWaits, cameWord, connector, lineageOf, botStarters, movedTargets, originWord, pathOf, pointAt, polyline, screenHeadline, sortStarting, startingState, workTree, type WorkRow } from './lineage';
import * as fx from './testing/fixtures';

const card = (x: number, y: number) => ({ x, y, w: 200, h: 50 });

describe('connector', () => {
  it('goes across between cards side by side, from facing edge to facing edge', () => {
    const c = connector(card(0, 0), card(300, 100));
    expect(c.a).toEqual({ x: 200, y: 25 });
    expect(c.b).toEqual({ x: 300, y: 125 });
    // Leaving and arriving level, pulled halfway across.
    expect(c.c1).toEqual({ x: 250, y: 25 });
    expect(c.c2).toEqual({ x: 250, y: 125 });
    // And the other way round.
    const back = connector(card(300, 100), card(0, 0));
    expect(back.a).toEqual({ x: 300, y: 125 });
    expect(back.b).toEqual({ x: 200, y: 25 });
  });

  it('bows out past one side of cards one over the other, clear of both', () => {
    const c = connector(card(10, 0), card(0, 60));
    expect(c.a).toEqual({ x: 10, y: 25 });
    expect(c.b).toEqual({ x: 0, y: 85 });
    expect(c.c1.x).toBeLessThan(0);
    expect(c.c2.x).toBe(c.c1.x);
    // Its farthest point is left of both cards.
    expect(Math.min(...polyline(c).map((p) => p.x))).toBeLessThan(0);
    const r = connector(card(10, 0), card(0, 60), 'right');
    expect(r.a).toEqual({ x: 210, y: 25 });
    expect(r.b).toEqual({ x: 200, y: 85 });
    expect(r.c1.x).toBeGreaterThan(210);
  });

  it('bows further for cards further apart, up to a limit', () => {
    const near = connector(card(0, 0), card(0, 60));
    const far = connector(card(0, 0), card(0, 400));
    const farthest = connector(card(0, 0), card(0, 5000));
    expect(far.c1.x).toBeLessThan(near.c1.x);
    expect(farthest.c1.x).toBe(-90);
  });
});

describe('the curve', () => {
  const c = connector(card(0, 0), card(300, 100));

  it('starts and ends at its ends', () => {
    expect(pointAt(c, 0)).toEqual(c.a);
    expect(pointAt(c, 1)).toEqual(c.b);
    const pts = polyline(c, 10);
    expect(pts).toHaveLength(11);
    expect(pts[10]).toEqual(c.b);
  });

  it('has its arrowhead pointing where it arrives, behind the tip', () => {
    // Arriving from the left, level: both barbs are left of the tip, one above and one below.
    const [b1, b2] = arrowhead(c, 8, 0.5);
    expect(b1.x).toBeLessThan(c.b.x);
    expect(b2.x).toBeLessThan(c.b.x);
    expect(Math.sign(b1.y - c.b.y)).toBe(-Math.sign(b2.y - c.b.y));
    expect(Math.hypot(b1.x - c.b.x, b1.y - c.b.y)).toBeCloseTo(8);
  });

  it('writes itself as an SVG path', () => {
    expect(pathOf(c)).toBe('M 200.0 25.0 C 250.0 25.0, 250.0 125.0, 300.0 125.0');
  });
});

describe('cameOf', () => {
  it('lists the sessions that came of one', () => {
    const s = (key: string, from?: string) => ({ session: fx.session({ key, origin: from ? { key: from, how: 'fork' } : undefined }) });
    const all = [s('a'), s('b', 'a'), s('c', 'b'), s('d', 'a')];
    expect(cameOf('a', all).map((x) => x.session.key)).toEqual(['b', 'd']);
    expect(cameOf('d', all)).toEqual([]);
    // Not the headless runs its commands started, which its row counts.
    const run = { session: fx.session({ key: 'r', headless: true, origin: { key: 'a', how: 'started' } }) };
    expect(cameOf('a', [...all, run]).map((x) => x.session.key)).toEqual(['b', 'd']);
  });
});

describe('lineageOf', () => {
  it('tells a fork into another account as a move', () => {
    const lane = fx.lane();
    const placed = (key: string, account: string, from?: string) => ({ lane, session: fx.session({ key, account, origin: from ? { key: from, how: 'fork' } : undefined }) });
    const all = [placed('claude:claude:a', 'claude'), placed('claude:claude2:b', 'claude2', 'claude:claude:a'), placed('claude:claude:c', 'claude', 'claude:claude:a')];
    const homes = new Map(all.map((p) => [p.session.key, p]));
    const moved = lineageOf(all[1].session, homes);
    expect(moved.from?.session.key).toBe('claude:claude:a');
    expect(originWord(moved.from!.how)).toBe('Moved from');
    // The original lists the move apart from a fork in its own account.
    expect(lineageOf(all[0].session, homes).to.map((k) => `${cameWord(k.how)} ${k.session.key}`)).toEqual(['Moved to claude:claude2:b', 'Forked into claude:claude:c']);
  });

  it('tells a helper its agent started as its helper', () => {
    const lane = fx.lane();
    const boss = { lane, session: fx.session({ key: 'claude:claude:boss' }) };
    const helper = { lane, session: fx.session({ key: 'codex:codex:rev', origin: { key: 'claude:claude:boss', how: 'started' }, helper: { parent: 'claude:claude:boss' } }) };
    const started = { lane, session: fx.session({ key: 'codex:codex:other', origin: { key: 'claude:claude:boss', how: 'started' } }) };
    const homes = new Map([boss, helper, started].map((p) => [p.session.key, p]));
    expect(originWord(lineageOf(helper.session, homes).from!.how)).toBe('Helper of');
    expect(lineageOf(boss.session, homes).to.map((k) => `${cameWord(k.how)} ${k.session.key}`)).toEqual(['Its helper codex:codex:rev', 'Started codex:codex:other']);
    // An automatic review of a PR it opened is its helper too, though nothing started it from there.
    const review = { lane, session: fx.session({ key: 'codex:codex:review', helper: { parent: 'claude:claude:boss', pr: 'acme/app#7' } }) };
    homes.set(review.session.key, review);
    expect(lineageOf(boss.session, homes).to.map((k) => `${cameWord(k.how)} ${k.session.key}`)).toContain('Its helper codex:codex:review');
    expect(lineageOf(review.session, homes).from).toBeNull();
    // A helper whose original parent moved points `from` at the moved copy (Helper of), even if
    // the helper itself was forked from an earlier helper session.
    const movedBoss = { lane, session: fx.session({ key: 'claude:claude2:boss-moved', account: 'claude2', origin: { key: 'claude:claude:boss', how: 'fork' } }) };
    const movedHelper = { lane, session: fx.session({ key: 'codex:codex:rev2', origin: { key: 'claude:claude:boss', how: 'started' }, helper: { parent: 'claude:claude2:boss-moved' } }) };
    const forkedHelper = { lane, session: fx.session({ key: 'codex:codex:rev3', origin: { key: 'codex:codex:rev', how: 'fork' }, helper: { parent: 'claude:claude2:boss-moved' } }) };
    homes.set(movedBoss.session.key, movedBoss);
    homes.set(movedHelper.session.key, movedHelper);
    homes.set(forkedHelper.session.key, forkedHelper);
    expect(lineageOf(movedHelper.session, homes).from?.session.key).toBe('claude:claude2:boss-moved');
    expect(originWord(lineageOf(movedHelper.session, homes).from!.how)).toBe('Helper of');
    expect(lineageOf(forkedHelper.session, homes).from?.session.key).toBe('claude:claude2:boss-moved');
    expect(originWord(lineageOf(forkedHelper.session, homes).from!.how)).toBe('Helper of');
    expect(lineageOf(movedBoss.session, homes).to.map((k) => `${cameWord(k.how)} ${k.session.key}`)).toEqual(['Its helper codex:codex:rev2', 'Its helper codex:codex:rev3']);
  });
});

describe('cameTree', () => {
  it('keeps in sight what’s at work, waits on you or has a turn to see, waiting first, and folds what’s finished', () => {
    const lane = fx.lane();
    const at = (n: number) => fx.NOW - n * 60_000;
    const kin = (key: string, status: Session['status'], mins: number, more: Partial<Session> = {}) => ({ lane, how: 'helper' as const, session: fx.session({ key, title: key, status, startedAt: at(mins), lastPromptAt: at(mins), lastActivity: at(mins), ...more }) });
    const to = [kin('working', 'working', 1), kin('asks', 'needs', 5), kin('idle', 'idle', 2), kin('unread', 'unread', 3), kin('failed', 'error', 9), kin('stopped', 'stopped', 4), kin('put-away', 'needs', 6, { archived: true })];
    const side = (id: string, running: boolean, more: { open?: boolean; answeredAt?: number } = {}) => ({ id, question: `why ${id}?`, asked: 1, running, open: false, startedAt: at(7), lastAt: at(7), ...more });
    const run = (key: string, status: Session['status']) => ({ lane, how: 'started' as const, session: fx.session({ key, status, startedAt: at(8), headless: true }) });
    const tree = cameTree({ to, runs: [run('r1', 'idle')], sides: [side('answering', true), side('answered', false), side('unread-answer', false, { answeredAt: at(6) }), side('open', false, { open: true })], starting: [] });
    const keys = (lines: ReturnType<typeof cameTree>['shown']) => lines.map((l) => (l.kind === 'kin' ? l.kin.session.key : l.kind === 'side' ? l.side.id : l.kind));
    expect(keys(tree.shown)).toEqual(['asks', 'failed', 'working', 'unread', 'answering', 'unread-answer', 'open']);
    expect(keys(tree.folded).sort()).toEqual(['answered', 'idle', 'put-away', 'runs', 'stopped']);
    // Runs come into sight while one waits on you.
    expect(keys(cameTree({ to: [], runs: [run('r1', 'idle'), run('r2', 'needs')], sides: [], starting: [] }).shown)).toEqual(['runs']);
  });

  it('orders non-working sessions by lastActivity so an older attached session with recent activity rises to the top, while working sessions hold still by when their turn began', () => {
    const lane = fx.lane();
    const at = (n: number) => fx.NOW - n * 60_000;
    const kin = (key: string, over: Partial<Session>) => ({ lane, how: 'helper' as const, session: fx.session({ key, title: key, ...over }) });
    // Started 10 days ago, active 10m ago: should sort ahead of idle helpers started and finished 45m ago.
    const oldAttached = kin('attached', { status: 'idle', startedAt: at(10 * 24 * 60), lastPromptAt: at(12), lastActivity: at(10) });
    const recentIdle = kin('recent-idle', { status: 'idle', startedAt: at(60), lastPromptAt: at(60), lastActivity: at(45) });
    const olderIdle = kin('older-idle', { status: 'idle', startedAt: at(120), lastPromptAt: at(120), lastActivity: at(90) });
    // Two working sessions: `work-new` began its turn more recently even though `work-old` ticked later.
    const workOld = kin('work-old', { status: 'working', startedAt: at(30), statusSince: at(20), lastPromptAt: at(20), lastActivity: at(1) });
    const workNew = kin('work-new', { status: 'working', startedAt: at(10), statusSince: at(5), lastPromptAt: at(5), lastActivity: at(4) });
    // A side conversation whose latest follow-up happened 25m ago sorts between 10m and 45m.
    const side = { id: 'side', question: 'why?', asked: 2, running: false, open: false, startedAt: at(200), lastAt: at(25) };

    const tree = cameTree({ to: [olderIdle, recentIdle, oldAttached, workOld, workNew], runs: [], sides: [side], starting: [] });
    const keys = (lines: ReturnType<typeof cameTree>['shown']) => lines.map((l) => (l.kind === 'kin' ? l.kin.session.key : l.kind === 'side' ? l.side.id : l.kind));
    expect(keys(tree.shown)).toEqual(['work-new', 'work-old']);
    expect(keys(tree.folded)).toEqual(['attached', 'side', 'recent-idle', 'older-idle']);
  });

  it('says one waits on you only when the board lists it so: not snoozed, nor set aside for its side conversation', () => {
    expect(kinWaits({ status: 'needs', snoozedUntil: null })).toBe(true);
    expect(kinWaits({ status: 'error', snoozedUntil: null })).toBe(true);
    expect(kinWaits({ status: 'needs', snoozedUntil: 9_999 })).toBe(false);
    expect(kinWaits({ status: 'needs', snoozedUntil: null, aside: 1 } as Parameters<typeof kinWaits>[0])).toBe(false);
    expect(kinWaits({ status: 'working', snoozedUntil: null })).toBe(false);
  });
});

describe('cameLines', () => {
  it('lists what came of a session, its runs together and its side conversations among them, most recently active first', () => {
    const lane = fx.lane();
    const at = (n: number) => fx.NOW - n * 60_000;
    const boss = { lane, session: fx.session({ key: 'boss', title: 'Boss' }) };
    const fork = { lane, session: fx.session({ key: 'fork', title: 'A fork', startedAt: at(30), lastActivity: at(30), origin: { key: 'boss', how: 'fork' } }) };
    const run = (key: string, mins: number) => ({ lane, session: fx.session({ key, startedAt: at(mins), lastActivity: at(mins), headless: true, origin: { key: 'boss', how: 'started' } }) });
    const homes = new Map([boss, fork, run('r1', 50), run('r2', 10)].map((p) => [p.session.key, p]));
    const side = (id: string, mins: number) => ({ id, question: `why ${id}?`, asked: 1, running: false, open: false, startedAt: at(mins), lastAt: at(mins) });
    const lineage = lineageOf(boss.session, homes, { sides: { boss: [side('s1', 5), side('s2', 40)], other: [side('x', 1)] } });
    expect(lineage.to.map((k) => k.session.key)).toEqual(['fork']);
    expect(lineage.runs.map((k) => k.session.key).sort()).toEqual(['r1', 'r2']);
    const lines = cameLines(lineage);
    expect(lines.map(cameLineWords)).toEqual(['On the side: why s1?', '2 headless runs', 'Forked into A fork', 'On the side: why s2?']);
    // The runs go by the latest of them, which leads their line.
    expect(lines[1].kind === 'runs' && lines[1].runs[0].session.key).toBe('r2');
    expect(cameLines(lineageOf(fork.session, homes))).toEqual([]);
  });

  it('lists a start whose session is still on its way among them, by how its prompt opens', () => {
    const lane = fx.lane();
    const at = (n: number) => fx.NOW - n * 60_000;
    const boss = { lane, session: fx.session({ key: 'boss', title: 'Boss' }) };
    const review = { lane, session: fx.session({ key: 'review', title: 'Review the diff', startedAt: at(20), lastActivity: at(20), helper: { parent: 'boss' } }) };
    const homes = new Map([boss, review].map((p) => [p.session.key, p]));
    const start = { at: at(4), account: 'codex', harness: 'Codex', lane: lane.id, place: lane.callsign, helper: true, opens: 'Draft the northwind release notes', terminal: 'Rex', stuck: false, screen: null, pid: null, choices: [] };
    const untitled = { ...start, at: at(30), helper: false, opens: null };
    const lineage = lineageOf(boss.session, homes, { starting: { boss: [start, untitled], other: [start] } });
    expect(lineage.starting).toEqual([start, untitled]);
    // The latest started first: the one the header shows while the rest are folded away.
    expect(cameLines(lineage).map(cameLineWords)).toEqual(['Its helper, starting: Draft the northwind release notes', 'Its helper Review the diff', 'Started, starting: Codex on codex']);
    expect(lineageOf(review.session, homes, { starting: { boss: [start] } }).starting).toEqual([]);
    // One stuck in its terminal waits on you, so it comes first however long ago it started.
    const stuck = { ...untitled, helper: true, opens: 'Check the atlas migration', stuck: true, screen: '  \n  Hooks need review\n› 1. Review hooks', pid: 4242, choices: [{ number: 1, words: 'Review hooks' }] };
    const waiting = lineageOf(boss.session, homes, { starting: { boss: [start, stuck] } });
    expect(cameLines(waiting).map(cameLineWords)).toEqual(['Its helper, starting: Check the atlas migration', 'Its helper, starting: Draft the northwind release notes', 'Its helper Review the diff']);
    expect(screenHeadline(stuck.screen!)).toBe('Hooks need review');
    expect(startingState(stuck)).toBe('“Hooks need review”');
    expect(startingState({ ...stuck, screen: null })).toBe('Waiting in Rex');
    expect(startingState(start)).toBe('Starting');
    expect(sortStarting([start, untitled, stuck]).map((x) => x.at)).toEqual([stuck.at, start.at, untitled.at]);
  });

  it('resolves a helper attached under a bot with no live session to the bot’s stand-in', () => {
    const lane = fx.lane({ id: '/r/app' });
    const attached = { lane, session: fx.session({ key: 'claude:c:s', title: 'Fix CI', helper: { parent: 'bot:b-sec', report: true } }) };
    const homes = new Map([[attached.session.key, attached]]);
    const botItem = { id: 'b-sec', slug: 'sec', name: 'Security', prompt: 'Watch.', folder: '/r/app', worktree: '/r/app', account: '', freshAfter: '', quiet: true, paused: false, may: { send: true, start: true, wake: false }, createdAt: 0, updatedAt: 0, n: 0, waiting: 0, triggers: [], past: [], runs: [], notes: '/n.md' };
    const lin = lineageOf(attached.session, homes, { sides: {}, starting: {}, bots: [botItem], lanes: [lane] });
    expect(lin.from?.how).toBe('helper');
    expect(lin.from?.session.key).toBe('bot:b-sec');
    expect(lin.from?.session.title).toBe('Security');
  });
});

describe('movedTargets', () => {
  it('follows authoritative Session.movedTo chains and ignores kept handoffs or forks without movedTo', () => {
    const lane = fx.lane();
    const a = { lane, session: fx.session({ key: 'claude:claude:a', account: 'claude', archived: true, movedTo: 'claude:claude2:b' }) };
    const b = { lane, session: fx.session({ key: 'claude:claude2:b', account: 'claude2', archived: true, movedTo: 'claude:claude3:c', origin: { key: 'claude:claude:a', how: 'fork' } }) };
    const c = { lane, session: fx.session({ key: 'claude:claude3:c', account: 'claude3', origin: { key: 'claude:claude2:b', how: 'fork' } }) };
    // A kept cross-account handoff (`keep: true`) has origin.how === 'fork' on another account,
    // but the engine does NOT set `movedTo` on its source — so it must not show as moved.
    const keptSrc = { lane, session: fx.session({ key: 'claude:claude:kept', account: 'claude' }) };
    const keptCopy = { lane, session: fx.session({ key: 'codex:codex:keptcopy', account: 'codex', origin: { key: 'claude:claude:kept', how: 'fork' } }) };
    // A same-account worktree/resume move WITH `movedTo` from the engine is included.
    const sameOld = { lane, session: fx.session({ key: 'claude:claude:old', account: 'claude', archived: true, movedTo: 'claude:claude:new' }) };
    const sameNew = { lane, session: fx.session({ key: 'claude:claude:new', account: 'claude' }) };
    const homes = new Map([a, b, c, keptSrc, keptCopy, sameOld, sameNew].map((p) => [p.session.key, p]));
    const targets = movedTargets(homes);
    expect(targets.get('claude:claude:a')?.session.key).toBe('claude:claude3:c');
    expect(targets.get('claude:claude2:b')?.session.key).toBe('claude:claude3:c');
    expect(targets.has('claude:claude3:c')).toBe(false);
    expect(targets.has('claude:claude:kept')).toBe(false);
    expect(targets.get('claude:claude:old')?.session.key).toBe('claude:claude:new');
  });

  it('resolves remote device prefixes and guards against cycles', () => {
    const lane = fx.lane();
    const remoteFrom = { lane, session: fx.session({ key: '@mini:claude:claude:a', account: 'claude', movedTo: 'claude:claude2:b' }) };
    const remoteTo = { lane, session: fx.session({ key: '@mini:claude:claude2:b', account: 'claude2' }) };
    const x = { lane, session: fx.session({ key: 'claude:claude:x', account: 'claude', movedTo: 'claude:claude2:y' }) };
    const y = { lane, session: fx.session({ key: 'claude:claude2:y', account: 'claude2', movedTo: 'claude:claude:x' }) };
    const targets = movedTargets(new Map([remoteFrom, remoteTo, x, y].map((p) => [p.session.key, p])));
    expect(targets.get('@mini:claude:claude:a')?.session.key).toBe('@mini:claude:claude2:b');
    expect(targets.get('claude:claude:x')?.session.key).toBe('claude:claude2:y');
    expect(targets.get('claude:claude2:y')?.session.key).toBe('claude:claude:x');
  });
});

describe('botStarters', () => {
  const sessionBot = { id: 'b1', slug: 'devops', name: 'DevOps', n: 2, current: true };
  const item = (over: Partial<BotItem> = {}): BotItem => ({ id: 'b1', slug: 'devops', name: 'DevOps', prompt: 'Watch.', folder: '/r/app', account: '', freshAfter: '', quiet: true, paused: false, may: { send: true, start: true, wake: false }, createdAt: 0, updatedAt: 0, n: 2, waiting: 0, triggers: [], past: [], runs: [], notes: '/n.md', session: 'claude:claude:bot', ...over });
  const homesOf = (...ps: { lane: ReturnType<typeof fx.lane>; session: Session }[]) => new Map(ps.map((p) => [p.session.key, p]));

  it('maps a full session a bot started to the bot, not a helper, a run, or what a session started', () => {
    const lane = fx.lane();
    const head = { lane, session: fx.session({ key: 'claude:claude:bot', bot: sessionBot }) };
    const full = { lane, session: fx.session({ key: 'claude:claude:full', origin: { key: 'claude:claude:bot', how: 'started' } }) };
    const helper = { lane, session: fx.session({ key: 'claude:claude:helper', origin: { key: 'claude:claude:bot', how: 'started' }, helper: { parent: 'claude:claude:bot' } }) };
    const run = { lane, session: fx.session({ key: 'claude:claude:run', headless: true, origin: { key: 'claude:claude:bot', how: 'started' } }) };
    const fork = { lane, session: fx.session({ key: 'claude:claude:fork', origin: { key: 'claude:claude:bot', how: 'fork' } }) };
    const plain = { lane, session: fx.session({ key: 'claude:claude:plain' }) };
    const ofPlain = { lane, session: fx.session({ key: 'claude:claude:ofplain', origin: { key: 'claude:claude:plain', how: 'started' } }) };
    const by = botStarters(homesOf(head, full, helper, run, fork, plain, ofPlain), [item()]);
    expect([...by.keys()]).toEqual(['claude:claude:full']);
    expect(by.get('claude:claude:full')?.name).toBe('DevOps');
    // Without the bots, there's no bot to name.
    expect(botStarters(homesOf(head, full), []).size).toBe(0);
  });

  it('finds the bot by an earlier conversation it took over from, off the board once archived', () => {
    const lane = fx.lane();
    const full = { lane, session: fx.session({ key: 'claude:claude:full', origin: { key: 'claude:claude:old', how: 'started' } }) };
    const bot = item({ past: [{ key: 'claude:claude:old', n: 1, from: 1, to: 2, ended: 'fresh' }] });
    expect(botStarters(homesOf(full), [bot]).get('claude:claude:full')?.id).toBe('b1');
    // And by its current one, before that session is on the board.
    const fresh = { lane, session: fx.session({ key: 'claude:claude:new', origin: { key: 'claude:claude:bot', how: 'started' } }) };
    expect(botStarters(homesOf(fresh), [item()]).get('claude:claude:new')?.id).toBe('b1');
  });
});

describe('workTree, the sessions a PR’s, a todo’s or a schedule’s panel lists', () => {
  const at = (minutes: number) => fx.NOW - minutes * 60_000;
  const lane = fx.lane({ id: '/w/atlas' });
  const placed = (...sessions: Session[]) => sessions.map((session) => ({ lane, session }));
  const said = (rows: WorkRow[]) => rows.map((r) => (r.kids.length > 0 ? [r.session.key, r.kids.map((k) => k.session.key)] : r.session.key));
  const busy = fx.session({ key: 'busy', status: 'working', statusSince: at(5), lastActivity: at(0) });
  const asks = fx.session({ key: 'asks', status: 'needs', lastActivity: at(300) });
  const idle = fx.session({ key: 'idle', status: 'idle', lastActivity: at(60) });
  const old = fx.session({ key: 'old', status: 'idle', lastActivity: at(600) });

  it('has the primary session first, then what waits on you, then the latest', () => {
    const t = workTree(placed(old, busy, idle, asks), { primary: 'old' });
    expect(said(t.shown)).toEqual(['old', 'asks', 'busy']);
    expect(said(t.all)).toEqual(['old', 'asks', 'busy', 'idle']);
    expect(t.folded.map((s) => s.key)).toEqual(['idle']);
  });

  it('hangs a session from the listed one it came of, and leaves the rest side by side', () => {
    const review = fx.session({ key: 'review', status: 'working', statusSince: at(2), helper: { parent: 'idle' }, origin: { key: 'idle', how: 'started' } });
    const fork = fx.session({ key: 'fork', status: 'idle', lastActivity: at(90), origin: { key: 'idle', how: 'fork' } });
    const apart = fx.session({ key: 'apart', status: 'unread', lastActivity: at(30), origin: { key: 'not-listed', how: 'started' } });
    const t = workTree(placed(fork, review, idle, apart));
    // Finished itself, it stays for the one at work under it, whose fold leaves out the other.
    expect(said(t.shown)).toEqual([['idle', ['review']], 'apart']);
    expect(said(t.all)).toEqual([['idle', ['review', 'fork']], 'apart']);
    expect(t.folded.map((s) => s.key)).toEqual(['fork']);
    expect(t.all[0].kids.map((k) => [k.from?.session.key, k.from?.how])).toEqual([
      ['idle', 'helper'],
      ['idle', 'fork'],
    ]);
  });

  it('puts one that came of one under another under that one too, a level deep', () => {
    const kid = fx.session({ key: 'kid', status: 'working', origin: { key: 'idle', how: 'started' } });
    const grandkid = fx.session({ key: 'grandkid', status: 'needs', helper: { parent: 'kid' }, origin: { key: 'kid', how: 'started' } });
    const t = workTree(placed(idle, kid, grandkid));
    expect(said(t.shown)).toEqual([['idle', ['grandkid', 'kid']]]);
    expect(t.shown[0].kids[0].from).toMatchObject({ how: 'helper', session: { key: 'kid' } });
  });

  it('goes by the one under another that wants you most', () => {
    const helper = fx.session({ key: 'helper', status: 'needs', lastActivity: at(200), helper: { parent: 'old' }, origin: { key: 'old', how: 'started' } });
    expect(said(workTree(placed(old, busy, helper)).shown)).toEqual([['old', ['helper']], 'busy']);
  });

  it('hangs the primary session from none, and goes round no circle', () => {
    const led = fx.session({ key: 'led', status: 'idle', origin: { key: 'idle', how: 'started' } });
    expect(said(workTree(placed(idle, led), { primary: 'led' }).all)).toEqual(['led', 'idle']);
    const a = fx.session({ key: 'a', origin: { key: 'b', how: 'started' } });
    const b = fx.session({ key: 'b', origin: { key: 'a', how: 'started' } });
    const c = fx.session({ key: 'c', origin: { key: 'a', how: 'started' } });
    expect(said(workTree(placed(a, b, c)).all).sort()).toEqual(['a', 'b', 'c']);
  });

  it('shows the latest when they’re all finished, an archived one only for want of another', () => {
    const gone = fx.session({ key: 'gone', status: 'idle', lastActivity: at(1), archived: true });
    expect(said(workTree(placed(old, gone, idle)).shown)).toEqual(['idle']);
    expect(workTree(placed(old, gone, idle)).folded.map((s) => s.key)).toEqual(['old', 'gone']);
    expect(said(workTree(placed(gone)).shown)).toEqual(['gone']);
    // One under an archived or an older session is the one to go to, with the one it's under.
    const kid = fx.session({ key: 'kid', status: 'idle', lastActivity: at(30), origin: { key: 'gone', how: 'started' } });
    expect(said(workTree(placed(gone, kid, idle)).shown)).toEqual([['gone', ['kid']]]);
    expect(workTree(placed(gone, kid, idle)).folded.map((s) => s.key)).toEqual(['idle']);
    expect(workTree([])).toEqual({ shown: [], all: [], folded: [] });
  });

  it('puts what’s apart after the rest, a worktree’s earlier work', () => {
    const before = fx.session({ key: 'before', status: 'needs', lastActivity: at(1), earlier: true });
    const t = workTree(placed(before, old, busy), { apart: (s) => !!s.earlier });
    expect(said(t.shown)).toEqual(['busy', 'before']);
    expect(said(t.all)).toEqual(['busy', 'old', 'before']);
  });

  it('keeps what it’s told to, a schedule’s latest run', () => {
    const t = workTree(placed(old, idle, busy), { keeps: (key) => key === 'old' });
    expect(said(t.shown)).toEqual(['busy', 'old']);
  });
});
