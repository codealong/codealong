import { describe, expect, it } from 'vitest';
import { BARE_SOURCE, botLink, botNamed, codealongLinkOf, codealongNameOf, exactSession, isSessionKey, matchingSessionKeys, mayYetCome, opened, remoteBotSession, scheduleLink, scheduleNamed, sessionLink, sessionLookup, sessionNamed, sessionNames, todoLink, todoNamed } from './codealongLinks';
import * as fx from './testing/fixtures';

describe('codealongLinkOf', () => {
  it('reads a session’s, todo’s, schedule’s, and bot’s link, as they’re written', () => {
    expect(codealongLinkOf('codealong://session/claude:claude2:0e0b493b-2877')).toEqual({ kind: 'session', name: 'claude:claude2:0e0b493b-2877' });
    expect(codealongLinkOf(sessionLink('@mini:codex:codex:019a'))).toEqual({ kind: 'session', name: '@mini:codex:codex:019a' });
    expect(codealongLinkOf(todoLink('t-mw9gxqs56cwt'))).toEqual({ kind: 'todo', id: 't-mw9gxqs56cwt' });
    expect(codealongLinkOf(scheduleLink('s-ops12345'))).toEqual({ kind: 'schedule', id: 's-ops12345' });
    expect(codealongLinkOf(botLink('ops-watch'))).toEqual({ kind: 'bot', name: 'ops-watch' });
    // However the scheme is capitalized, with a slash after it, or with more after the name.
    expect(codealongLinkOf(' Codealong://Session/claude:claude:s1/ ')).toEqual({ kind: 'session', name: 'claude:claude:s1' });
    expect(codealongLinkOf('codealong://todo/fix-login?from=notes#top')).toEqual({ kind: 'todo', id: 'fix-login' });
    expect(codealongLinkOf('Codealong://Schedule/s-ops12345/')).toEqual({ kind: 'schedule', id: 's-ops12345' });
    expect(codealongLinkOf('codealong://bot/ops-watch?tab=work')).toEqual({ kind: 'bot', name: 'ops-watch' });
  });

  it('reads nothing else as one', () => {
    for (const url of ['https://github.com/a/b/pull/1', 'codealong://link/cal1abc', 'codealong://session/', 'codealong://schedule/', 'codealong://bot/', 'codealong://worktree/x', 'codealong:session/x', 'files/a.txt', '']) expect(codealongLinkOf(url)).toBeNull();
  });

  it('finds a bare one in text without the punctuation after it', () => {
    const found = (text: string) => [...text.matchAll(new RegExp(BARE_SOURCE, 'g'))].map((m) => m[0]);
    expect(found('See codealong://session/claude:claude:s1, (codealong://todo/t-1), codealong://schedule/s-ops12345 and codealong://bot/ops.')).toEqual([
      'codealong://session/claude:claude:s1',
      'codealong://todo/t-1',
      'codealong://schedule/s-ops12345',
      'codealong://bot/ops',
    ]);
    expect(found('codealong://link/cal1abc and codealong://session/')).toEqual([]);
  });
});

describe('codealongNameOf', () => {
  it('takes a key, made id, or bot handle written alone, and no other code', () => {
    expect(codealongNameOf('claude:claude2:0e0b493b-2877-469f')).toEqual({ kind: 'session', name: 'claude:claude2:0e0b493b-2877-469f' });
    expect(codealongNameOf('@mini:opencode:work.acct:ses_01')).toEqual({ kind: 'session', name: '@mini:opencode:work.acct:ses_01' });
    expect(codealongNameOf('t-mw9gxqs56cwt')).toEqual({ kind: 'todo', id: 't-mw9gxqs56cwt' });
    expect(codealongNameOf('s-ops12345')).toEqual({ kind: 'schedule', id: 's-ops12345' });
    expect(codealongNameOf('bot:ops-watch')).toEqual({ kind: 'bot', name: 'ops-watch' });
    expect(codealongNameOf('b-ops12345')).toEqual({ kind: 'bot', name: 'b-ops12345' });
    for (const code of ['main', 'a:b', 'src/a.ts:12:4', 'codealong session show claude:claude:s1', 'http://x:80:1', 't-1', 's-1', 'T-mw9gxqs56cwt', 'bot:', 'std::fmt::Debug', '10:42:07']) expect(codealongNameOf(code), code).toBeNull();
  });
});

describe('sessionNamed', () => {
  const a = fx.session({ key: 'claude:claude:0e0b493b-aaaa' });
  const b = fx.session({ key: 'claude:claude2:0e0b77aa-bbbb' });
  const c = fx.session({ key: 'codex:codex:019a-cccc', archived: true });
  const listed = fx.lane({ id: '/r/app', sessions: [a, b] });
  // The board's own lanes list the archived one too, and the others again.
  const own = fx.lane({ id: '/r/app', sessions: [a, b, c] });
  const names = sessionNames([listed, own]);

  it('finds one by its key or id, in the first worktree that lists it', () => {
    expect(sessionNamed(names, 'claude:claude2:0e0b77aa-bbbb')).toEqual({ lane: listed, session: b });
    expect(sessionNamed(names, '0e0b493b-aaaa')?.session).toBe(a);
    expect(sessionNamed(names, 'codex:codex:019a-cccc')).toEqual({ lane: own, session: c });
  });

  it('finds one where it lives, not in a worktree it only visited, unless that’s all that lists it', () => {
    const home = fx.session({ key: 'claude:claude:roamer1' });
    const copy = { ...home, visitor: '/r/app' };
    const guest = fx.session({ key: 'claude:claude:guest001', visitor: '/r/elsewhere' });
    const visited = fx.lane({ id: '/r/visited', sessions: [copy, guest] });
    const lived = fx.lane({ id: '/r/app', sessions: [home] });
    const roaming = sessionNames([visited, lived]);
    expect(sessionNamed(roaming, 'claude:claude:roamer1')).toEqual({ lane: lived, session: home });
    expect(sessionNamed(roaming, 'roamer')?.session).toBe(home);
    expect(sessionNamed(roaming, 'guest001')).toEqual({ lane: visited, session: guest });
  });

  it('finds one by the start of its key or id when only one starts so, as the command does', () => {
    expect(sessionNamed(names, '0e0b49')?.session).toBe(a);
    expect(sessionNamed(names, 'codex:codex:')?.session).toBe(c);
    expect(sessionNamed(names, '0e0b77aa')?.session).toBe(b);
    // Two start with it; none does; nothing is named.
    expect(sessionNamed(names, '0e0b')).toBeNull();
    expect(sessionNamed(names, 'claude:claude3:x')).toBeNull();
    expect(sessionNamed(names, '')).toBeNull();
  });
});

describe('sessionNamed, in a conversation on another Mac', () => {
  const here = fx.session({ key: 'claude:claude:abc123' });
  const there = fx.session({ key: '@mini:claude:claude:abd999', id: 'abd999' });
  const twin = fx.session({ key: '@mini:claude:claude:abc123', id: 'abc123' });
  const names = sessionNames([fx.lane({ id: '/r/app', sessions: [here] }), fx.lane({ id: '@mini:/r/app', sessions: [there, twin] })]);

  it('takes a key, an id or the start of one as that Mac’s own, and never this Mac’s', () => {
    expect(sessionNamed(names, 'claude:claude:abd999', 'mini')?.session).toBe(there);
    expect(sessionNamed(names, 'claude:claude:abc123', 'mini')?.session).toBe(twin);
    expect(sessionNamed(names, 'abc123', 'mini')?.session).toBe(twin);
    expect(sessionNamed(names, 'abc1', 'mini')?.session).toBe(twin);
    expect(sessionNamed(names, 'claude:claude:abd', 'mini')?.session).toBe(there);
    // Two there start with it; and one only this Mac has isn't that Mac's.
    expect(sessionNamed(names, 'ab', 'mini')).toBeNull();
    const alone = sessionNames([fx.lane({ id: '/r/app', sessions: [here] }), fx.lane({ id: '@mini:/r/app', sessions: [there] })]);
    expect(sessionNamed(alone, 'claude:claude:abc123', 'mini')).toBeNull();
    expect(sessionNamed(alone, 'abc1', 'mini')).toBeNull();
    // One named with its Mac is that Mac's, whichever conversation names it.
    expect(sessionNamed(names, '@mini:claude:claude:abd999', 'mini')?.session).toBe(there);
    expect(sessionNamed(names, '@mini:claude:claude:abd999')?.session).toBe(there);
  });

  it('from this Mac’s conversations names this Mac’s first, then your other Macs’, as the command does', () => {
    expect(sessionNamed(names, 'claude:claude:abc123')?.session).toBe(here);
    expect(sessionNamed(names, 'abc123')?.session).toBe(here);
    expect(sessionNamed(names, 'abc1')?.session).toBe(here);
    expect(sessionNamed(names, 'abd9')?.session).toBe(there);
    // A key of another Mac's, written without the Mac, names nothing here.
    expect(sessionNamed(names, 'claude:claude:abd999')).toBeNull();
  });
});

describe('opened', () => {
  const there = fx.session({ key: '@mini:claude:claude:abd999', id: 'abd999' });
  const here = fx.session({ key: 'claude:claude:abc123' });
  const local = sessionNames([fx.lane({ id: '/r/app', sessions: [here] })]);
  const both = sessionNames([fx.lane({ id: '/r/app', sessions: [here] }), fx.lane({ id: '@mini:/r/app', sessions: [there] })]);
  const todos = [fx.todo({ id: 't-mw9gxqs56cwt' })];
  const schedules = [{ id: 's-ops12345', name: 'Ops alerts' } as unknown as Parameters<typeof scheduleNamed>[0][number]];
  const bots = [{ id: 'b-ops12345', slug: 'ops-watch', name: 'Ops Watch' } as unknown as Parameters<typeof botNamed>[0][number]];

  it('names the session, todo, schedule, or bot a link macOS opened is for', () => {
    expect(opened('codealong://session/claude:claude:abc123', local, todos)).toEqual({ session: { lane: local.get(here.key)!.lane, session: here } });
    expect(opened('codealong://session/@mini:claude:claude:abd999', both, todos)).toEqual({ session: both.get(there.key) });
    expect(opened('Codealong://todo/t-mw9gxqs', local, todos)).toEqual({ todo: todos[0] });
    expect(opened('codealong://schedule/s-ops12345', local, todos, schedules, bots)).toEqual({ schedule: schedules[0] });
    expect(opened('codealong://bot/ops-watch', local, todos, schedules, bots)).toEqual({ bot: bots[0] });
    expect(opened('codealong://bot/b-ops12345', local, todos, schedules, bots)).toEqual({ bot: bots[0] });
  });

  it('says what’s missing, and that a session may be on a device not read yet', () => {
    // Before your other devices are read, one of theirs isn't listed: it may yet be.
    expect(opened('codealong://session/@mini:claude:claude:abd999', local, todos)).toEqual({ none: 'There’s no session @mini:claude:claude:abd999 here.', awaits: '@mini:claude:claude:abd999' });
    expect(opened('codealong://todo/t-nosuch', local, todos)).toEqual({ none: 'There’s no todo t-nosuch here.', awaits: null });
    expect(opened('codealong://schedule/s-nosuch', local, todos, schedules, bots)).toEqual({ none: 'There’s no schedule s-nosuch here.', awaits: null });
    expect(opened('codealong://bot/nope', local, todos, schedules, bots)).toEqual({ none: 'There’s no bot nope here.', awaits: null });
    for (const url of ['codealong://link/cal1abc', 'codealong://session/', 'https://example.com', '']) expect(opened(url, both, todos)).toEqual({ none: 'That link names nothing Codealong shows.', awaits: null });
  });

  it('waits for a session while your devices are unread, or the one it may be on still reads its own', () => {
    const view = (...loading: string[]) => fx.devicesView({ devices: ['mini', 'studio'].map((short) => fx.deviceView({ short, loading: loading.includes(short) })) });
    expect(mayYetCome('abd999', null)).toBe(true);
    expect(mayYetCome('abd999', view())).toBe(false);
    // One named by its key alone may be on any of them; one named with its device, on that one.
    expect(mayYetCome('abd999', view('studio'))).toBe(true);
    expect(mayYetCome('@mini:claude:claude:abd999', view('studio'))).toBe(false);
    expect(mayYetCome('@mini:claude:claude:abd999', view('mini'))).toBe(true);
    expect(mayYetCome('@mini:claude:claude:abd999', fx.devicesView({ devices: [] }))).toBe(false);
  });
});

describe('todoNamed', () => {
  const todos = [fx.todo({ id: 't-mw9gxqs56cwt' }), fx.todo({ id: 't-mw9gxql1k8gf' }), fx.todo({ id: 'fix-login' })];

  it('finds a todo by its id, or the start of only one’s', () => {
    expect(todoNamed(todos, 'fix-login')).toBe(todos[2]);
    expect(todoNamed(todos, 't-mw9gxqs')).toBe(todos[0]);
    expect(todoNamed(todos, 't-mw9gxq')).toBeNull();
    expect(todoNamed(todos, 't-zz')).toBeNull();
    expect(todoNamed(todos, '')).toBeNull();
  });
});

describe('scheduleNamed', () => {
  const schedules = [
    { id: 's-new11111', name: 'Deploys' },
    { id: 's-ops22222', name: 'Ops alerts' },
  ] as unknown as Parameters<typeof scheduleNamed>[0];

  it('does not fall through to title when a recorded id no longer exists', () => {
    expect(scheduleNamed(schedules, 's-old99999', 'Deploys')).toBeNull();
    expect(scheduleNamed(schedules, 's-new11111', 'Deploys')).toBe(schedules[0]);
    expect(scheduleNamed(schedules, 's-new', 'Deploys')).toBe(schedules[0]);
    // Only falls back to title when no id was recorded.
    expect(scheduleNamed(schedules, '', 'Deploys')).toBe(schedules[0]);
  });
});

describe('remoteBotSession', () => {
  const localBot = fx.session({ key: 'claude:claude:loc1', bot: { id: 'b-loc', slug: 'orchestrator', name: 'Local Orchestrator', n: 1, current: true } });
  const miniBot = fx.session({ key: '@mini:claude:claude:min1', bot: { id: 'b-min', slug: 'orchestrator', name: 'Mini Orchestrator', n: 2, current: true } });
  const names = sessionNames([fx.lane({ id: '/r/app', sessions: [localBot] }), fx.lane({ id: '@mini:/r/app', sessions: [miniBot] })]);

  it('resolves a linked Mac’s bot session by slug/id and never returns this Mac’s bot', () => {
    expect(remoteBotSession(names, 'orchestrator', 'mini')?.session).toBe(miniBot);
    expect(remoteBotSession(names, 'bot:orchestrator', 'mini')?.session).toBe(miniBot);
    expect(remoteBotSession(names, 'b-min', 'mini')?.session).toBe(miniBot);
    // Another linked Mac without an orchestrator session does not match local or mini.
    expect(remoteBotSession(names, 'orchestrator', 'studio')).toBeNull();
  });
});

describe('isSessionKey and sessionLookup', () => {
  it('recognizes full local and remote session keys, not short prefixes', () => {
    expect(isSessionKey('claude:claude:11111111-aaaa-4b9a-9f0a-29131b7ebc07')).toBe(true);
    expect(isSessionKey('@mini:codex:codex:abc123')).toBe(true);
    expect(isSessionKey('11111111')).toBe(false);
    expect(isSessionKey('t-mw9gxqs56cwt')).toBe(false);
  });

  it('distinguishes missing (undefined) from ambiguous (null) session matches and exact vs prefix keys', () => {
    const a = fx.session({ key: 'claude:claude:dup-1111', id: 'dup-1111' });
    const b = fx.session({ key: 'claude:claude:dup-2222', id: 'dup-2222' });
    const peer = fx.session({ key: '@mini:claude:claude:peer-only', id: 'peer-only' });
    const names = sessionNames([fx.lane({ id: '/r/app', sessions: [a, b] }), fx.lane({ id: '@mini:/r/app', sessions: [peer] })]);
    expect(sessionLookup(names, 'dup-1111')?.session).toBe(a);
    expect(sessionLookup(names, 'dup-')).toBeNull();
    expect(sessionLookup(names, 'missing')).toBeUndefined();
    expect(exactSession(names, 'dup-1111')?.session).toBe(a);
    expect(exactSession(names, 'dup-1')).toBeNull();
    // Unqualified `exactSession` stays local-only so peers cannot shadow a local archived session.
    expect(exactSession(names, 'peer-only')).toBeNull();
    expect(exactSession(names, 'peer-only', 'mini')?.session).toBe(peer);
    expect(exactSession(names, peer.key)?.session).toBe(peer);
    expect([...matchingSessionKeys(names, 'dup-').values()].sort()).toEqual([a.key, b.key]);
  });
});
