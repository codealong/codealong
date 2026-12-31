import { describe, expect, it } from 'vitest';
import {
  availableBots,
  bareBotId,
  botAheadCount,
  botParentRef,
  botRowWhy,
  canSendBot,
  composePromptRows,
  defaultBotName,
  defaultBotProfiles,
  findStandInBots,
  projectDefaultBot,
  sendBotTargets,
  startUnderNote,
  startUnderTarget,
  withoutListedBotSessions,
} from './quickBots';
import { ALL_PROJECTS } from './quick';
import type { Board, BotItem, DevicesView, Lane, Session } from './types';
import type { SuggestRow } from './quickRows';

function bot(over: Partial<BotItem> = {}): BotItem {
  return {
    id: 'b-1',
    slug: 'coord',
    name: 'Coordinator',
    emoji: '🤖',
    prompt: 'Coordinate work.',
    folder: '/p/api',
    account: 'claude',
    freshAfter: '',
    paused: false,
    may: { start: true, send: true, wake: false },
    createdAt: 1,
    updatedAt: 100,
    n: 1,
    notes: '',
    past: [],
    triggers: [],
    runs: [],
    waiting: 0,
    starting: false,
    asks: [],
    carried: [],
    attached: [],
    ...over,
  };
}

function session(over: Partial<Session> = {}): Session {
  return {
    key: 'claude:a:1',
    harness: 'claude',
    account: 'a',
    title: 'Coordinator',
    status: 'idle',
    live: true,
    archived: false,
    headless: false,
    lastActivity: 200,
    lastPromptAt: 150,
    headline: '',
    detail: '',
    openTarget: '',
    ...over,
  } as Session;
}

function lane(over: Partial<Lane> = {}): Lane {
  return {
    id: '/p/api',
    path: '/p/api',
    project: 'Acme',
    repo: 'api',
    callsign: 'api',
    origin: 'main',
    lastActivity: 200,
    sessions: [],
    ...over,
  } as Lane;
}

function devices(over: Partial<DevicesView> = {}): DevicesView {
  return {
    enabled: true,
    me: { key: 'me', short: 'me', name: 'Book' },
    devices: [
      { key: 'k-mini', short: 'mini', name: 'Mac mini', color: 'blue', online: true, remoteControl: true, delegation: true } as DevicesView['devices'][number],
      { key: 'k-off', short: 'off', name: 'Studio', color: 'green', online: false, remoteControl: true, delegation: true } as DevicesView['devices'][number],
    ],
    lanes: [],
    bots: [],
    prs: [],
    prSessions: {},
    ...over,
  } as DevicesView;
}

describe('quickBots', () => {
  it('normalizes bare bot ids across local, prefixed, and linked forms', () => {
    expect(bareBotId('b-1')).toBe('b-1');
    expect(bareBotId('bot:b-1')).toBe('b-1');
    expect(bareBotId('@mini:b-1')).toBe('b-1');
    expect(bareBotId('@mini:bot:b-1')).toBe('b-1');
  });

  it('collects non-archived local and online linked bots, deduplicating by bare id with local first', () => {
    const local = bot({ id: 'b-1', name: 'Local Coord' });
    const archived = bot({ id: 'b-arch', name: 'Archived', archivedAt: 50 });
    const linkedSame = bot({ id: '@mini:b-1', name: 'Remote Copy' });
    const linkedOther = bot({ id: '@mini:b-2', name: 'Remote Helper' });
    const offline = bot({ id: '@off:b-3', name: 'Offline Bot' });
    const board = { bots: [local, archived], projects: [] } as Pick<Board, 'bots' | 'projects'>;
    const devs = devices({ bots: [linkedSame, linkedOther, offline] });
    expect(availableBots(board, devs).map((b) => b.id)).toEqual(['b-1', '@mini:b-2']);
  });

  it('resolves project default_bot by bare id across moved linked bots and fallback Improve project', () => {
    const moved = bot({ id: '@mini:b-coord', slug: 'codealong', name: 'Codealong' });
    const board = {
      bots: [],
      projects: [{ name: 'Codealong', lanes: 1, repos: [], defaultBot: 'b-coord' }],
    } as unknown as Pick<Board, 'bots' | 'projects'>;
    const devs = devices({ bots: [moved] });
    expect(projectDefaultBot(board, devs, 'Codealong')?.id).toBe('@mini:b-coord');
    expect(projectDefaultBot(board, devs, ALL_PROJECTS)).toBeNull();
    expect(projectDefaultBot(board, devs, ALL_PROJECTS, 'Codealong')?.id).toBe('@mini:b-coord');
  });

  it('describes queue depth, working turn, prompt-held, stopped, and Improve pictures', () => {
    const b = bot({ waiting: 2, status: { line: 'Triaging PRs', at: 100, session: 'claude:a:1' } });
    const working = session({ live: true, status: 'working' });
    expect(botAheadCount(b, working)).toBe(3);
    expect(botRowWhy(b, working, 2)).toContain('3 ahead of this');
    expect(botRowWhy(b, working, 2)).toContain('Triaging PRs');
    expect(botRowWhy(b, working, 2)).toContain('includes 2 window pictures');

    const held = session({ live: true, status: 'needs', asks: false });
    expect(botRowWhy(bot({ waiting: 1 }), held)).toContain('Queues until its prompt is answered · 1 ahead of this');
    expect(botRowWhy(bot(), session({ live: false, status: 'stopped' }))).toContain('Resumes out of sight');
    expect(botRowWhy(bot(), null)).toContain('Starts a session out of sight');
  });

  it('offers the default bot at once, first and only once however Jev suggests it, unless Jev likes another better', () => {
    const coord = bot({ id: 'b-coord', slug: 'coord', name: 'Coordinator', session: 'claude:a:bot' });
    const botSess = session({ key: 'claude:a:bot', bot: { id: 'b-coord', slug: 'coord', name: 'Coordinator', n: 1, current: true } as Session['bot'] });
    const otherSess = session({ key: 'claude:a:other', title: 'Lock screen notifications' });
    const l = lane({ sessions: [botSess, otherSess] });
    const foundRow = { kind: 'session' as const, key: 'claude:a:found', group: 'found' as const, lane: l, session: session({ key: 'claude:a:found' }), marks: [] };
    const base = { defaultBot: coord, prompt: true, improveShots: 0, allLanes: [l], devices: null, sendToRow: [], ranked: [foundRow], standInBots: [], showAll: false, foundLimit: 6, moreRow: [], foundTodos: [], foundPrs: [] };
    const suggest = (sess: Session, p: number): SuggestRow => ({ kind: 'suggest', key: `send:${sess.key}`, group: 'suggested', s: { kind: 'send', key: `send:${sess.key}`, lane: l, session: sess, p } });
    const keys = (over: Partial<Parameters<typeof composePromptRows>[0]>) => composePromptRows({ ...base, suggested: [], ...over }).map((r) => r.key);

    // Before Jev answers, over what the prompt's words found.
    expect(keys({})).toEqual(['bot-handoff:b-coord', 'claude:a:found']);

    // Jev picks the same bot, a runner-up session behind it: one row, with Jev's probability.
    const dedup = composePromptRows({ ...base, suggested: [suggest(botSess, 0.91), suggest(otherSess, 0.09)] });
    expect(dedup.map((r) => r.key)).toEqual(['bot-handoff:b-coord', 'send:claude:a:other', 'claude:a:found']);
    expect(dedup[0].kind === 'bot' && dedup[0].p).toBe(0.91);

    // Jev likes another session better: that one is first.
    expect(keys({ suggested: [suggest(otherSess, 0.9)] })).toEqual(['send:claude:a:other', 'bot-handoff:b-coord', 'claude:a:found']);

    // A search's own finds come first, and who else could take it after them.
    expect(keys({ prompt: false, suggested: [suggest(otherSess, 0.9)] })).toEqual(['claude:a:found', 'send:claude:a:other', 'bot-handoff:b-coord']);
    expect(keys({ defaultBot: null })).toEqual(['claude:a:found']);
  });

  it('lists stand-in and linked bots at the top of Send to and deduplicates their sessions below', () => {
    const localStandIn = bot({ id: 'b-stand', slug: 'release', name: 'Release captain', project: 'Acme', takes: 'Releases and changelogs' });
    const liveBot = bot({ id: 'b-live', slug: 'sec', name: 'Security', project: 'Acme', session: 'claude:a:sec' });
    const linked = bot({ id: '@mini:b-rem', slug: 'ops', name: 'Ops', project: 'Acme' });
    const secSess = session({ key: 'claude:a:sec', bot: { id: 'b-live', slug: 'sec', name: 'Security', n: 1, current: true } as Session['bot'] });
    const normalSess = session({ key: 'claude:a:plain', title: 'Plain task' });
    const l = lane({ sessions: [secSess, normalSess] });
    const board = { bots: [localStandIn, liveBot], projects: [{ name: 'Acme', lanes: 1, repos: [], defaultBot: 'b-rem' }] } as unknown as Pick<Board, 'bots' | 'projects'>;
    const devs = devices({ bots: [linked] });

    const targets = sendBotTargets(board, devs, [l], 'Acme', '');
    expect(targets.map((r) => r.bot.id)).toEqual(['@mini:b-rem', 'b-live', 'b-stand']);
    expect(targets.every((r) => r.group === 'bots')).toBe(true);

    const filtered = withoutListedBotSessions(
      {
        rows: [
          { kind: 'session', key: secSess.key, group: 'sendto', lane: l, session: secSess, marks: [] },
          { kind: 'session', key: normalSess.key, group: 'sendto', lane: l, session: normalSess, marks: [] },
        ],
        count: 2,
      },
      targets,
    );
    expect(filtered?.rows.map((r) => r.key)).toEqual(['claude:a:plain']);
    expect(filtered?.count).toBe(1);
  });

  it('finds stand-in bots by name, slug, or takes during normal search', () => {
    const standIn = bot({ id: 'b-rel', slug: 'release', name: 'Release captain', project: 'Acme', takes: 'Changelogs and tagging' });
    const withSess = bot({ id: 'b-sec', slug: 'security', name: 'Security', project: 'Acme', session: 'claude:a:sec' });
    const l = lane({ sessions: [session({ key: 'claude:a:sec' })] });
    const board = { bots: [standIn, withSess], projects: [] } as unknown as Pick<Board, 'bots' | 'projects'>;

    expect(findStandInBots(board, null, [l], 'Acme', 'release').map((r) => r.bot.id)).toEqual(['b-rel']);
    expect(findStandInBots(board, null, [l], 'Acme', 'bot:release').map((r) => r.bot.id)).toEqual(['b-rel']);
    expect(findStandInBots(board, null, [l], 'Acme', 'changelogs').map((r) => r.bot.id)).toEqual(['b-rel']);
    expect(findStandInBots(board, null, [l], 'Acme', 'security')).toEqual([]);

    // When the same stand-in bot is both suggested by Jev (`suggest-bot:...`) and matched in search
    // (`bot:...`), the two rows keep distinct keys so clicking the search row opens rather than sends.
    const foundRows = findStandInBots(board, null, [l], 'Acme', 'release');
    const suggestRow: SuggestRow = { kind: 'suggest', key: 'suggest-bot:b-rel', group: 'suggested', s: { kind: 'bot', key: 'suggest-bot:b-rel', bot: standIn, session: null, device: null, p: 0.8 } };
    const composed = composePromptRows({
      defaultBot: null,
      prompt: true,
      improveShots: 0,
      suggested: [suggestRow],
      allLanes: [l],
      devices: null,
      sendToRow: [],
      ranked: [],
      standInBots: foundRows,
      showAll: false,
      foundLimit: 6,
      moreRow: [],
      foundTodos: [],
      foundPrs: [],
    });
    expect(composed.map((r) => r.key)).toEqual(['suggest-bot:b-rel', 'bot:b-rel']);
  });

  it('builds Default bot picker options storing bare ids and preserving offline ids', () => {
    const devs = devices();
    const local = bot({ id: 'b-1', name: 'Atlas' });
    const linked = bot({ id: '@mini:b-2', name: 'Patrol' });
    expect(defaultBotProfiles([local, linked], devs, 'b-offline')).toEqual([
      { id: '', name: 'None' },
      { id: 'b-1', name: 'Atlas' },
      { id: 'b-2', name: 'Patrol · Mac mini' },
      { id: 'b-offline', name: 'b-offline (offline or missing)' },
    ]);
    expect(defaultBotName('b-2', [local, linked], devs)).toBe('Patrol · Mac mini');
    expect(defaultBotName('b-offline', [local, linked], devs)).toBe('b-offline (offline or missing)');
    expect(defaultBotName(null, [local, linked], devs)).toBeNull();
  });

  it('excludes linked bots on Macs without remote control or delegation from send targets while keeping them in search and Settings', () => {
    const noControl = bot({ id: '@noc:b-nc', slug: 'noc', name: 'No Control', project: 'Acme' });
    const noDeleg = bot({ id: '@nod:b-nd', slug: 'nod', name: 'No Delegation', project: 'Acme' });
    const ready = bot({ id: '@mini:b-ok', slug: 'ok', name: 'Ready Remote', project: 'Acme' });
    const devs = devices({
      devices: [
        { key: 'k-mini', short: 'mini', name: 'Mac mini', color: 'blue', online: true, remoteControl: true, delegation: true } as DevicesView['devices'][number],
        { key: 'k-nc', short: 'noc', name: 'Locked Mac', color: 'amber', online: true, remoteControl: false, delegation: true } as DevicesView['devices'][number],
        { key: 'k-nd', short: 'nod', name: 'Old Mac', color: 'green', online: true, remoteControl: true, delegation: false } as DevicesView['devices'][number],
      ],
      bots: [noControl, noDeleg, ready],
    });
    const boardNc = { bots: [], projects: [{ name: 'Acme', lanes: 1, repos: [], defaultBot: 'b-nc' }] } as unknown as Pick<Board, 'bots' | 'projects'>;
    const boardNd = { bots: [], projects: [{ name: 'Acme', lanes: 1, repos: [], defaultBot: 'b-nd' }] } as unknown as Pick<Board, 'bots' | 'projects'>;
    const boardOk = { bots: [], projects: [{ name: 'Acme', lanes: 1, repos: [], defaultBot: 'b-ok' }] } as unknown as Pick<Board, 'bots' | 'projects'>;

    expect(canSendBot(noControl, devs)).toBe(false);
    expect(canSendBot(noDeleg, devs)).toBe(false);
    expect(canSendBot(ready, devs)).toBe(true);
    expect(projectDefaultBot(boardNc, devs, 'Acme')).toBeNull();
    expect(projectDefaultBot(boardNd, devs, 'Acme')).toBeNull();
    expect(projectDefaultBot(boardOk, devs, 'Acme')?.id).toBe('@mini:b-ok');
    expect(sendBotTargets(boardOk, devs, [], 'Acme', '').map((r) => r.bot.id)).toEqual(['@mini:b-ok']);
    // Search and Settings picker still see all online bots so they can be viewed or kept configured.
    expect(availableBots(boardOk, devs).map((b) => b.id)).toEqual(['@noc:b-nc', '@nod:b-nd', '@mini:b-ok']);
    expect(findStandInBots(boardOk, devs, [], 'Acme', 'no').map((r) => r.bot.id)).toEqual(['@noc:b-nc', '@nod:b-nd']);
    expect(defaultBotProfiles(availableBots(boardOk, devs), devs, '').map((o) => o.id)).toEqual(['', 'b-nc', 'b-nd', 'b-ok']);
  });

  it('builds bot parent refs and resolves start-under-bot eligibility across Cases A–E', () => {
    const localBot = bot({ id: 'b-1', name: 'Atlas' });
    const miniBot = bot({ id: '@mini:b-2', name: 'Patrol' });
    const lockedBot = bot({ id: '@noc:b-3', name: 'Locked' });
    const devs = devices({
      devices: [
        { key: 'k-mini', short: 'mini', name: 'Mac mini', color: 'blue', online: true, remoteControl: true, delegation: true } as DevicesView['devices'][number],
        { key: 'k-noc', short: 'noc', name: 'Locked Mac', color: 'amber', online: true, remoteControl: false, delegation: true } as DevicesView['devices'][number],
        { key: 'k-off', short: 'off', name: 'Studio', color: 'green', online: false, remoteControl: true, delegation: true } as DevicesView['devices'][number],
      ],
    });
    const normalLane = lane();
    const chatLane = lane({ startsChats: true });

    expect(botParentRef(localBot)).toBe('bot:b-1');
    expect(botParentRef(miniBot)).toBe('@mini:bot:b-2');

    // Case A (local+local), B (mini+mini), C (mini bot + local lane), D (local bot + mini lane) all eligible.
    expect(startUnderTarget(localBot, devs, { deviceNow: null, lane: normalLane, forTodos: 0, listen: false, appSelected: false })).toEqual({ bot: localBot, device: null });
    expect(startUnderTarget(miniBot, devs, { deviceNow: 'mini', lane: normalLane, forTodos: 0, listen: false, appSelected: false })?.device?.short).toBe('mini');
    expect(startUnderTarget(miniBot, devs, { deviceNow: null, lane: normalLane, forTodos: 0, listen: false, appSelected: false })?.device?.short).toBe('mini');
    expect(startUnderTarget(localBot, devs, { deviceNow: 'mini', lane: normalLane, forTodos: 0, listen: false, appSelected: false })).toEqual({ bot: localBot, device: null });

    // Case E (mini bot + studio lane), locked linked Mac, and non-eligible starts (chat, todos, listen, app) return null.
    expect(startUnderTarget(miniBot, devs, { deviceNow: 'studio', lane: normalLane, forTodos: 0, listen: false, appSelected: false })).toBeNull();
    expect(startUnderTarget(lockedBot, devs, { deviceNow: null, lane: normalLane, forTodos: 0, listen: false, appSelected: false })).toBeNull();
    expect(startUnderTarget(localBot, devs, { deviceNow: null, lane: chatLane, forTodos: 0, listen: false, appSelected: false })).toBeNull();
    expect(startUnderTarget(localBot, devs, { deviceNow: null, lane: normalLane, forTodos: 1, listen: false, appSelected: false })).toBeNull();
    expect(startUnderTarget(localBot, devs, { deviceNow: null, lane: normalLane, forTodos: 0, listen: true, appSelected: false })).toBeNull();
    expect(startUnderTarget(localBot, devs, { deviceNow: null, lane: normalLane, forTodos: 0, listen: false, appSelected: true })).toBeNull();

    expect(startUnderNote(localBot, null)).toBe('Reports back to Atlas. ');
    expect(startUnderNote(miniBot, devs.devices[0])).toBe('Reports back to Patrol on Mac mini. ');
  });
});
