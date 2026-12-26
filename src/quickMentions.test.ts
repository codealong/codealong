import { describe, expect, it } from 'vitest';
import { botMentionAt, completedBotMention, mentionBotRows, mentionedHandOffRow, resolvedBotMention } from './quickMentions';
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
    expect(mentionedHandOffRow(emptyPrompt!, lanes, devs).mentionPrompt).toBe('');

    expect(resolvedBotMention('@unknown hello', [sec, ops], lanes, devs)).toBeNull();
    expect(resolvedBotMention('@security', [sec, ops], lanes, devs)).toBeNull();
  });
});
