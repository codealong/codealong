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
  quickActiveKey,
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
    quiet: true,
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

  it('leads with Hand to <Bot> immediately, deduplicates Jev picking the same bot, and yields to another matched session or search', () => {
    const coord = bot({ id: 'b-coord', slug: 'coord', name: 'Coordinator', session: 'claude:a:bot' });
    const botSess = session({ key: 'claude:a:bot', bot: { id: 'b-coord', slug: 'coord', name: 'Coordinator', n: 1, current: true } as Session['bot'] });
    const otherSess = session({ key: 'claude:a:other', title: 'Lock screen notifications' });
    const l = lane({ sessions: [botSess, otherSess] });
    const base = {
      defaultBot: coord,
      promptLike: true,
      improveShots: 0,
      asSearch: false,
      allLanes: [l],
      devices: null,
      sendToRow: [],
      sendToIn: null as 'suggested' | 'found' | null,
      ranked: [],
      standInBots: [],
      showAll: false,
      foundLimit: 6,
      moreRow: [],
      foundTodos: [],
      foundPrs: [],
    };

    // Before Jev answers: Hand to Coordinator leads for Enter.
    const immediate = composePromptRows({ ...base, suggested: [] });
    expect(immediate.handOffLeads).toBe(true);
    expect(immediate.rows[0].kind).toBe('bot');

    // Jev picks the same bot at #1 with a runner-up session behind it: Hand to still leads with
    // Jev's probability, keeping the runner-up second rather than letting it hijack Enter.
    const sameBotSuggest: SuggestRow = { kind: 'suggest', key: 'send:claude:a:bot', group: 'suggested', s: { kind: 'send', key: 'send:claude:a:bot', lane: l, session: botSess, p: 0.91 } };
    const otherSuggest: SuggestRow = { kind: 'suggest', key: 'send:claude:a:other', group: 'suggested', s: { kind: 'send', key: 'send:claude:a:other', lane: l, session: otherSess, p: 0.09 } };
    const dedup = composePromptRows({ ...base, suggested: [sameBotSuggest, otherSuggest] });
    expect(dedup.handOffLeads).toBe(true);
    expect(dedup.rows[0].key).toBe('bot-handoff:b-coord');
    expect(dedup.rows[0].kind === 'bot' && dedup.rows[0].p).toBe(0.91);
    expect(dedup.rows[1].key).toBe('send:claude:a:other');

    // Jev explicitly matches another session at #1: that session leads, Hand to sits after Suggested.
    const otherFirst: SuggestRow = { kind: 'suggest', key: 'send:claude:a:other', group: 'suggested', s: { kind: 'send', key: 'send:claude:a:other', lane: l, session: otherSess, p: 0.9 } };
    const yielded = composePromptRows({ ...base, suggested: [otherFirst] });
    expect(yielded.handOffLeads).toBe(false);
    expect(yielded.rows[0].key).toBe('send:claude:a:other');
    expect(yielded.rows[1].key).toBe('bot-handoff:b-coord');

    // Jev says search: Hand to does not hijack Enter, even when search found no rows.
    const search = composePromptRows({ ...base, suggested: [], asSearch: true });
    expect(search.handOffLeads).toBe(false);
    expect(
      quickActiveKey({
        activeKey: null,
        keys: [search.handOffKey!, 'sendto', 'compose'],
        asSearch: true,
        inSendTo: false,
        handOffKey: search.handOffKey,
        handOffLeads: search.handOffLeads,
        startLeads: false,
        appLeads: false,
      }),
    ).toBe('sendto');
    expect(
      quickActiveKey({
        activeKey: null,
        keys: [search.handOffKey!, 'compose'],
        asSearch: true,
        inSendTo: false,
        handOffKey: search.handOffKey,
        handOffLeads: search.handOffLeads,
        startLeads: false,
        appLeads: false,
      }),
    ).toBe('compose');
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
      promptLike: true,
      improveShots: 0,
      suggested: [suggestRow],
      asSearch: false,
      allLanes: [l],
      devices: null,
      sendToRow: [],
      sendToIn: null,
      ranked: [],
      standInBots: foundRows,
      showAll: false,
      foundLimit: 6,
      moreRow: [],
      foundTodos: [],
      foundPrs: [],
    });
    expect(composed.rows.map((r) => r.key)).toEqual(['suggest-bot:b-rel', 'bot:b-rel']);
    expect(new Set(composed.rows.map((r) => r.key)).size).toBe(composed.rows.length);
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
