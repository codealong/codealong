import { describe, expect, it } from 'vitest';
import * as fx from '../testing/fixtures';
import { cleanUpCandidates } from './CleanUpListDialog';

const DAY = 864e5;
const NOW = 100 * DAY;

describe('cleanUpCandidates', () => {
  const wt = (name: string, daysAgo: number, over: Parameters<typeof fx.lane>[0] = {}) =>
    fx.lane({ id: `/Users/me/projects/northwind-app/.claude/worktrees/${name}`, callsign: name, origin: 'claude-app', lastActivity: NOW - daysAgo * DAY, cleanup: { ok: true }, ...over });

  it('lists the ones unused that long, oldest first, and counts the rest', () => {
    const lanes = [wt('fresh', 1), wt('older', 9), wt('oldest', 30), wt('kept', 12, { cleanup: { ok: false, why: '3 uncommitted files' } })];
    const { listed, fresh } = cleanUpCandidates(lanes, NOW, 7 * DAY);
    expect(listed.map((l) => l.callsign)).toEqual(['oldest', 'kept', 'older']);
    expect(fresh).toBe(1);
  });

  it('goes by a later use its check found, as an archived session or a folder made since', () => {
    const lanes = [wt('made-today', 30), wt('idle', 30)];
    const { listed, fresh } = cleanUpCandidates(lanes, NOW, 7 * DAY, { [lanes[0].id]: NOW - DAY, [lanes[1].id]: NOW - 60 * DAY });
    expect(listed.map((l) => l.callsign)).toEqual(['idle']);
    expect(fresh).toBe(1);
  });

  it('leaves out what neither Clean up nor Delete would take, and what isn’t read yet', () => {
    const lanes = [
      wt('main', 30, { origin: 'main' }),
      wt('folder', 30, { origin: 'folder' }),
      wt('reused', 30, { reuse: 'free' }),
      wt('running', 30, { sessions: [fx.session({ live: true })] }),
      wt('unread', 30, { cleanup: null }),
      wt('elsewhere', 30, { device: { id: 'mac-2', name: 'Studio' } as never }),
      wt('chats', 30, { startsChats: true }),
    ];
    expect(cleanUpCandidates(lanes, NOW, 7 * DAY)).toEqual({ listed: [], fresh: 0 });
  });
});
