import { describe, expect, it, vi } from 'vitest';
import { blockedMentionRow, botMentionAt, completedBotMention, knownBotsFor, mentionBotRows, mentionedHandOffRow, resolvedBotMention } from './quickMentions';
import { botRowMenuSpec } from './ui/useQuickMenus';
import type { Board, BotItem, DevicesView, Lane } from './types';

function bot(over: Partial<BotItem> = {}): BotItem {
  return {
    id: 'b-1',
    slug: 'security',
    name: 'Security obligations',
    emoji: '🛡️',
    prompt: 'Keep security clean.',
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
    project: 'Northwind',
    ...over,
  };
}

function devices(over: Partial<DevicesView> = {}): DevicesView {
  return {
    enabled: true,
    me: { key: 'me', short: 'me', name: 'Book' },
    devices: [
      { key: 'k-mini', short: 'mini', name: 'Mac mini', color: 'blue', online: true, remoteControl: true, delegation: true } as DevicesView['devices'][number],
      { key: 'k-nc', short: 'noc', name: 'Locked Mac', color: 'amber', online: true, remoteControl: false, delegation: true } as DevicesView['devices'][number],
    ],
    lanes: [],
    bots: [],
    prs: [],
    prSessions: {},
    ...over,
  } as DevicesView;
}

describe('quickMentions', () => {
  it('detects leading @ mentions only while caret is in the leading handle token', () => {
    expect(botMentionAt('@', 1)).toEqual({ start: 0, end: 1, query: '' });
    expect(botMentionAt('@sec', 4)).toEqual({ start: 0, end: 4, query: 'sec' });
    expect(botMentionAt('  @bot:sec', 10)).toEqual({ start: 2, end: 10, query: 'sec' });
    // Caret after space: no longer typing the handle.
    expect(botMentionAt('@security fix it', 10)).toBeNull();
    // Mid-sentence @ (email, username): never treated as a leading mention.
    expect(botMentionAt('ping @security about this', 14)).toBeNull();
  });

  it('completes @handle with a trailing space while preserving existing prompt text', () => {
    const m = botMentionAt('@sec', 4)!;
    expect(completedBotMention('@sec', m, { slug: 'security' })).toEqual({ text: '@security ', caret: 10 });
    const m2 = botMentionAt('@sec tighten spacing', 4)!;
    expect(completedBotMention('@sec tighten spacing', m2, { slug: 'security' })).toEqual({ text: '@security tighten spacing', caret: 10 });
  });

  it('lists sendable local and linked bots (active and stand-in), prioritizing prefix and default', () => {
    const sec = bot({ id: 'b-sec', slug: 'security', name: 'Security obligations', project: 'Northwind' });
    const rel = bot({ id: 'b-rel', slug: 'release', name: 'Release captain', project: 'Kestrel', takes: 'Changelogs and tags' });
    const linkedOk = bot({ id: '@mini:b-ops', slug: 'ops', name: 'Ops', project: 'Northwind' });
    const linkedBlocked = bot({ id: '@noc:b-no', slug: 'locked', name: 'Locked', project: 'Northwind' });
    const board = {
      bots: [sec, rel],
      projects: [{ name: 'Northwind', lanes: 1, repos: [], defaultBot: 'b-sec' }],
    } as unknown as Pick<Board, 'bots' | 'projects'>;
    const devs = devices({ bots: [linkedOk, linkedBlocked] });

    const all = mentionBotRows(board, devs, [], 'Northwind', '');
    expect(all.map((r) => r.bot.id)).toEqual(['b-sec', '@mini:b-ops', 'b-rel']);
    expect(all.every((r) => r.group === 'mention')).toBe(true);

    const filtered = mentionBotRows(board, devs, [], 'Northwind', 'rel');
    expect(filtered.map((r) => r.bot.id)).toEqual(['b-rel']);
  });

  it('resolves completed @slug <prompt> mentions and strips the handle cleanly', () => {
    const sec = bot({ id: 'b-sec', slug: 'security', name: 'Security obligations' });
    const ops = bot({ id: '@mini:b-ops', slug: 'ops', name: 'Ops' });
    const devs = devices({ bots: [ops] });
    const lanes: Lane[] = [];

    const hit = resolvedBotMention('@security tighten the button spacing', [sec, ops], lanes, devs);
    expect(hit?.bot.id).toBe('b-sec');
    expect(hit?.prompt).toBe('tighten the button spacing');

    const linked = resolvedBotMention('@ops   restart staging', [sec, ops], lanes, devs);
    expect(linked?.bot.id).toBe('@mini:b-ops');
    expect(linked?.device?.short).toBe('mini');
    expect(linked?.prompt).toBe('restart staging');

    const emptyPrompt = resolvedBotMention('@security ', [sec, ops], lanes, devs);
    expect(emptyPrompt?.bot.id).toBe('b-sec');
    expect(emptyPrompt?.prompt).toBe('');
    expect(mentionedHandOffRow(emptyPrompt!, lanes, devs)).toMatchObject({ mentionPrompt: '', group: 'bots' });

    expect(resolvedBotMention('@unknown hello', [sec, ops], lanes, devs)).toBeNull();
    expect(resolvedBotMention('@security', [sec, ops], lanes, devs)).toBeNull();
  });

  it('disambiguates shared slugs across local and linked Macs and never silently routes a bare shared slug', () => {
    const localRel = bot({ id: 'b-local', slug: 'release', name: 'Release captain' });
    const miniRel = bot({ id: '@mini:b-mini', slug: 'release', name: 'Release captain' });
    const devs = devices({ bots: [miniRel] });
    const board = { bots: [localRel], projects: [] } as unknown as Pick<Board, 'bots' | 'projects'>;

    // Both bots appear with device-qualified handles (`here/release` and `mac-mini/release`).
    const candidates = mentionBotRows(board, devs, [], 'Northwind', 'rel');
    expect(candidates.map((r) => [r.bot.id, r.mentionHandle])).toEqual([
      ['b-local', 'here/release'],
      ['@mini:b-mini', 'mac-mini/release'],
    ]);

    // Picking the linked bot completes with its qualified handle and resolves back to the linked bot.
    const linkedRow = candidates.find((r) => r.bot.id === '@mini:b-mini')!;
    const completed = completedBotMention('@rel', botMentionAt('@rel', 4)!, linkedRow.bot, linkedRow.mentionHandle);
    expect(completed.text).toBe('@mac-mini/release ');
    const resolvedLinked = resolvedBotMention(`${completed.text}cut v2`, [localRel, miniRel], [], devs);
    expect(resolvedLinked?.bot.id).toBe('@mini:b-mini');
    expect(resolvedLinked?.prompt).toBe('cut v2');

    // Picking the local bot resolves back to the local bot.
    const resolvedLocal = resolvedBotMention('@here/release cut v2', [localRel, miniRel], [], devs);
    expect(resolvedLocal?.bot.id).toBe('b-local');

    // Bare `@release` is ambiguous when shared across machines and must not silently route to local.
    expect(resolvedBotMention('@release cut v2', [localRel, miniRel], [], devs)).toBeNull();

    // Two linked Macs with the same display label fall back to their short ids.
    const studioA = bot({ id: '@dev1:b-a', slug: 'deploy', name: 'Deploy' });
    const studioB = bot({ id: '@dev2:b-b', slug: 'deploy', name: 'Deploy' });
    const twoSameLabel = devices({
      devices: [
        { key: 'k-1', short: 'dev1', name: 'Mac Studio', color: 'blue', online: true, remoteControl: true, delegation: true } as DevicesView['devices'][number],
        { key: 'k-2', short: 'dev2', name: 'Mac Studio', color: 'green', online: true, remoteControl: true, delegation: true } as DevicesView['devices'][number],
      ],
      bots: [studioA, studioB],
    });
    const sameLabelRows = mentionBotRows({ bots: [], projects: [] } as unknown as Pick<Board, 'bots' | 'projects'>, twoSameLabel, [], 'Northwind', 'dep');
    expect(sameLabelRows.map((r) => [r.bot.id, r.mentionHandle])).toEqual([
      ['@dev1:b-a', 'dev1/deploy'],
      ['@dev2:b-b', 'dev2/deploy'],
    ]);
    expect(resolvedBotMention('@dev2/deploy run it', [studioA, studioB], [], twoSameLabel)?.bot.id).toBe('@dev2:b-b');
  });

  it('produces a blocked row for ambiguous shared slugs and offline/locked linked bots, leaving unknown handles alone', () => {
    const localRel = bot({ id: 'b-local', slug: 'release', name: 'Release captain' });
    const miniRel = bot({ id: '@mini:b-mini', slug: 'release', name: 'Release captain' });
    const offlineOps = bot({ id: '@off:b-ops', slug: 'ops', name: 'Ops' });
    const devs = devices({
      devices: [
        { key: 'k-mini', short: 'mini', name: 'Mac mini', color: 'blue', online: true, remoteControl: true, delegation: true } as DevicesView['devices'][number],
        { key: 'k-off', short: 'off', name: 'Studio', color: 'green', online: false, remoteControl: true, delegation: true } as DevicesView['devices'][number],
      ],
      bots: [miniRel, offlineOps],
    });
    const known = knownBotsFor({ bots: [localRel] }, devs);

    const ambiguous = blockedMentionRow('@release draft notes', known, [], devs);
    expect(ambiguous?.mentionBlockedTitle).toBe('Pick which @release bot');
    expect(ambiguous?.mentionBlocked).toContain('@here/release or @mac-mini/release');
    expect(ambiguous?.session).toBeNull();

    const offline = blockedMentionRow('@ops restart staging', known, [], devs);
    expect(offline?.bot.id).toBe('@off:b-ops');
    expect(offline?.mentionBlocked).toContain("Studio isn't connected");

    // Ambiguous device-qualified handles (two linked Macs sharing both label and slug) also block
    // rather than falling through as ordinary text.
    const studioA = bot({ id: '@dev1:b-a', slug: 'deploy', name: 'Deploy' });
    const studioB = bot({ id: '@dev2:b-b', slug: 'deploy', name: 'Deploy' });
    const twoStudios = devices({
      devices: [
        { key: 'k-1', short: 'dev1', name: 'Mac Studio', color: 'blue', online: true, remoteControl: true, delegation: true } as DevicesView['devices'][number],
        { key: 'k-2', short: 'dev2', name: 'Mac Studio', color: 'green', online: true, remoteControl: true, delegation: true } as DevicesView['devices'][number],
      ],
      bots: [studioA, studioB],
    });
    const studioKnown = knownBotsFor({ bots: [] }, twoStudios);
    for (const typed of ['@mac-studio/deploy run it', '@mac-studio:deploy run it']) {
      const blocked = blockedMentionRow(typed, studioKnown, [], twoStudios);
      expect(blocked?.mentionBlockedTitle).toBe('Pick which @mac-studio' + (typed.includes('/') ? '/' : ':') + 'deploy bot');
      expect(blocked?.mentionBlocked).toContain('@dev1/deploy or @dev2/deploy');
      expect(blocked?.session).toBeNull();
    }

    // Context menu omits Send on blocked rows (and returns null for ambiguous multi-bot placeholders).
    const noopNoted = (_d: unknown, _v: unknown, run: () => void) => run;
    expect(botRowMenuSpec(ambiguous!, noopNoted as never, vi.fn(), vi.fn(), () => [])).toBeNull();
    const offMenu = botRowMenuSpec(offline!, noopNoted as never, vi.fn(), vi.fn(), () => []);
    expect(offMenu?.every((item) => item === 'separator' || !item.label.startsWith('Send this prompt'))).toBe(true);

    expect(blockedMentionRow('@unknown hello', known, [], devs)).toBeNull();
  });
});
