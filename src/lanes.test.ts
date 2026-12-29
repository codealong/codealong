import { describe, expect, it } from 'vitest';
import reconnectRs from '../src-tauri/crates/engine/src/reconnect.rs?raw';
import { asideable, ageFiltered, apiErrorWords, archivedShows, bayOf, botHelperListed, branchLabel, bySession, byStatusTime, holdsReusable, isFinished, waitsFinished, closable, cutOffWords, endedOnApiError, endedPhrase, endedSignedOut, exitsItsOwnWay, filterByAge, foldsOf, foldWords, helperLine, helperName, helpersAwayWord, helperStands, homeOf, inboxCounts, laneWaits, LIMIT_CARRY_ON_GRACE_MS, limitPhrase, limitWords, listedStatus, liveOrLatest, narrowed, relaned, rowPrsOf, runsShownKey, seenable, sessionFlag, sessionHeadline, sessionPrs, sidesListed, sidesShownKey, signedOutWords, stoppable, unattended, waitingHelpersWords, waitingOnHelpers, waitsInBackground, withoutAccount, workingFor, workingSince } from './lanes';
import { raisedBy } from './raised';
import { chipWord } from './prStatus';
import * as fx from './testing/fixtures';
import type { Lane, Pr, PrItem, Session, SideGlance } from './types';

const NOW = 1_790_200_000_000;
const DAY = 86_400_000;

const session = (key: string, status: Session['status'], lastActivity: number, lastPromptAt = lastActivity): Session => fx.session({ key, status, lastActivity, lastPromptAt });
const pr = (state: Pr['state'], failed = 0): Pr => fx.pr({ state, checks: fx.checks({ passed: 3, failed }) });
const lane = (sessions: Session[], p: Pr | null): Lane => {
  const [bay, glyph] = bayOf(sessions, p);
  return fx.lane({ id: '/r', sessions, pr: p, bay, glyph, headline: 'from the engine', detail: 'x' });
};

describe('bayOf', () => {
  it('follows the engine: agents first, then the PR', () => {
    expect(bayOf([session('a', 'needs', NOW)], pr('open'))).toEqual(['needs', 'needs']);
    // A PR that needs work doesn't make the worktree need you.
    expect(bayOf([session('a', 'idle', NOW)], pr('open', 2))).toEqual(['review', 'idle']);
    expect(bayOf([], pr('changes'))).toEqual(['review', 'idle']);
    expect(bayOf([session('a', 'unread', NOW)], pr('open', 2))).toEqual(['unread', 'unread']);
    expect(bayOf([session('a', 'working', NOW)], pr('open', 2))).toEqual(['working', 'working']);
    expect(bayOf([], pr('merged'))).toEqual(['merged', 'idle']);
    expect(bayOf([], null)).toEqual(['idle', 'idle']);
  });
});

describe('ageFiltered', () => {
  const stuck = session('stuck', 'needs', NOW - 3 * DAY);
  const mine = session('mine', 'working', NOW - 60_000);

  it("drops old sessions and takes the lane's status from the rest", () => {
    const l = ageFiltered(lane([stuck, mine], null), NOW - DAY, 'in the last 24 hours');
    expect(l.sessions.map((s) => s.key)).toEqual(['mine']);
    expect([l.bay, l.glyph]).toEqual(['working', 'working']);
  });

  it('writes a plain headline when nothing active is left', () => {
    const l = ageFiltered(lane([stuck], pr('open')), NOW - DAY, 'in the last 24 hours');
    expect(l.bay).toBe('review');
    expect(l.headline).toBe('#7 Fix it');
    expect(ageFiltered(lane([stuck], null), NOW - DAY, 'in the last 24 hours').headline).toBe('No agents active in the last 24 hours');
  });

  it('takes the headline from the agent that sets the new status', () => {
    const done = { ...session('done', 'unread', NOW - 3_600_000), headline: '`claude` · Fix it', detail: 'Pushed the fix' };
    const l = ageFiltered(lane([stuck, done], pr('merged')), NOW - DAY, 'in the last 24 hours');
    expect([l.bay, l.headline, l.detail]).toEqual(['unread', '`claude` · Fix it', 'Pushed the fix']);
  });

  it('names an agent that is left when the one the engine named is filtered out, in the same bay', () => {
    // Two wait on you; the engine names the one that has waited longest, which is older than the cutoff.
    const waited = { ...session('waited', 'needs', NOW - 3 * DAY), headline: '`claude` asks you · Old question', detail: 'Which one?' };
    const asking = { ...session('asking', 'needs', NOW - 3_600_000), headline: '`codex` asks for approval · New work', detail: 'rm -rf build' };
    const l = { ...lane([waited, asking], null), headline: waited.headline, detail: waited.detail };
    const aged = ageFiltered(l, NOW - DAY, 'in the last 24 hours');
    expect(aged.sessions.map((s) => s.key)).toEqual(['asking']);
    expect([aged.bay, aged.glyph, aged.headline, aged.detail]).toEqual(['needs', 'needs', asking.headline, asking.detail]);
    // Still the same copy while the worktree and the cutoff are, so its row skips rendering.
    expect(ageFiltered(l, NOW - DAY, 'in the last 24 hours')).toBe(aged);
    // The one that's first in the engine's order, whatever order they come in.
    const fresh = { ...session('fresh', 'needs', NOW - 60_000), statusSince: NOW - 60_000, headline: '`claude` needs you · Newest', detail: null };
    const out = ageFiltered({ ...l, sessions: [waited, fresh, asking] }, NOW - DAY, 'in the last 24 hours');
    expect(out.headline).toBe(asking.headline);
  });

  it('leaves archived sessions out of the status, as the engine does', () => {
    const archived = { ...session('put-away', 'needs', NOW - 60_000), archived: true };
    const old = session('old', 'idle', NOW - 3 * DAY);
    const l = fx.lane({ id: '/r', sessions: [old, archived], pr: null, bay: 'idle', glyph: 'idle', headline: 'from the engine', detail: 'x' });
    const aged = ageFiltered(l, NOW - DAY, 'in the last 24 hours');
    expect([aged.bay, aged.glyph, aged.headline]).toEqual(['idle', 'idle', 'from the engine']);
  });

  it('leaves a lane alone when nothing in it is filtered out', () => {
    const l = lane([stuck, mine], null);
    expect(ageFiltered(l, NOW - 4 * DAY, '')).toBe(l);
    expect(ageFiltered(l, 0, '')).toBe(l);
  });

  it('gives back the same copy for the same lane and cutoff, so its row can skip rendering between pushes', () => {
    const l = lane([stuck, mine], null);
    const first = ageFiltered(l, NOW - DAY, 'in the last 24 hours');
    expect(ageFiltered(l, NOW - DAY, 'in the last 24 hours')).toBe(first);
    const later = ageFiltered(l, NOW - DAY + 15_000, 'in the last 24 hours');
    expect(later).not.toBe(first);
    expect(later.sessions.map((s) => s.key)).toEqual(['mine']);
    expect(ageFiltered({ ...l }, NOW - DAY, 'in the last 24 hours')).not.toBe(first);
  });
});

describe('filterByAge', () => {
  const quiet = { ...lane([session('old', 'unread', NOW - 5 * DAY)], null), id: '/r/quiet', lastActivity: NOW - 5 * DAY };
  const busy = { ...lane([session('mine', 'working', NOW - 60_000)], null), id: '/r/busy', lastActivity: NOW - 60_000 };

  it('keeps pinned worktrees however quiet, with only their recent sessions', () => {
    const shown = filterByAge([quiet, busy], NOW - DAY, new Set(['/r/quiet']), 'in the last 24 hours');
    expect(shown.map((l) => l.id)).toEqual(['/r/quiet', '/r/busy']);
    expect(shown[0].sessions).toEqual([]);
    expect([shown[0].bay, shown[0].headline]).toEqual(['idle', 'No agents active in the last 24 hours']);
  });

  it('drops quiet worktrees that are not pinned, and filters nothing without a cutoff', () => {
    expect(filterByAge([quiet, busy], NOW - DAY, new Set(), '').map((l) => l.id)).toEqual(['/r/busy']);
    const all = [quiet, busy];
    expect(filterByAge(all, 0, new Set(), '')).toBe(all);
  });
});

describe('bySession', () => {
  it('orders by status, then by when you last sent a prompt, not by activity', () => {
    // `old` is busier right now, but you asked `recent` more recently.
    const old = session('old', 'working', NOW, NOW - 3_600_000);
    const recent = session('recent', 'working', NOW - 300_000, NOW - 600_000);
    const done = session('done', 'unread', NOW - 60_000, NOW - 60_000);
    expect([old, recent, done].sort(bySession).map((s) => s.key)).toEqual(['recent', 'old', 'done']);
    // A tie is settled by the key, as the engine settles it, whatever order they came in.
    const twins = [session('b', 'idle', NOW, NOW), session('a', 'idle', NOW, NOW)];
    expect([...twins].sort(bySession).map((s) => s.key)).toEqual(['a', 'b']);
    expect([...twins].reverse().sort(bySession).map((s) => s.key)).toEqual(['a', 'b']);
  });

  it('says who moved one to the top: an agent by its session’s title, you by nothing', () => {
    expect(raisedBy({ at: 1 })).toBe('');
    expect(raisedBy({ at: 1, agent: true, byTitle: 'Orchestrator' })).toBe(' by Orchestrator');
    expect(raisedBy({ at: 1, agent: true })).toBe(' by an agent');
  });

  it('puts one moved to the top first among its own status, as the engine does', () => {
    const top = { ...session('top', 'unread', NOW, NOW), raised: { at: NOW, agent: true } };
    const needs = session('needs', 'needs', NOW - 60_000, NOW - 60_000);
    const done = session('done', 'unread', NOW - 60_000, NOW - 60_000);
    expect([done, top, needs].sort(bySession).map((s) => s.key)).toEqual(['needs', 'top', 'done']);
  });

  it('lists the finished turns that are only yours to read after the ones that want something', () => {
    const finished = { sure: true, why: ['#12 merged'] };
    // You prompted `wrapped` last and it has waited longest, but nothing is left for you there.
    const wrapped = { ...session('wrapped', 'unread', NOW - 3_600_000, NOW), finished };
    const open = session('open', 'unread', NOW - 60_000, NOW - 600_000);
    expect([wrapped, open].sort(bySession).map((s) => s.key)).toEqual(['open', 'wrapped']);
    expect([wrapped, open].sort(byStatusTime).map((s) => s.key)).toEqual(['open', 'wrapped']);
    // One moved to the top still goes first, and one you've seen keeps its place among the idle.
    const top = { ...wrapped, key: 'top', raised: { at: NOW } };
    expect([open, top].sort(bySession).map((s) => s.key)).toEqual(['top', 'open']);
    expect([open, top].sort(byStatusTime).map((s) => s.key)).toEqual(['top', 'open']);
    const seen = { ...session('seen', 'idle', NOW, NOW), finished };
    const idle = session('idle', 'idle', NOW - 60_000, NOW - 60_000);
    expect([idle, seen].sort(bySession).map((s) => s.key)).toEqual(['seen', 'idle']);
    expect(waitsFinished(wrapped) && !waitsFinished(seen) && !waitsFinished(open)).toBe(true);
    expect(isFinished(wrapped) && isFinished(seen) && isFinished({ ...seen, status: 'stopped' }) && !isFinished(open) && !isFinished({ ...wrapped, status: 'working' })).toBe(true);
  });

  it('lists Needs you as a queue, the longest wait first, as the engine does', () => {
    const waiting = (key: string, since: number, prompt: number) => ({ ...session(key, 'needs', since, prompt), statusSince: since });
    // You prompted `fresh` last, but `waited` has waited longer.
    const waited = waiting('waited', NOW - 3_600_000, NOW - 4_000_000);
    const fresh = waiting('fresh', NOW - 60_000, NOW - 120_000);
    expect([fresh, waited].sort(bySession).map((s) => s.key)).toEqual(['waited', 'fresh']);
  });
});

describe('narrowed', () => {
  const mixed = { ...lane([session('w', 'working', NOW), session('u', 'unread', NOW), session('i', 'idle', NOW)], pr('open', 1)), id: '/r/mixed' };

  it('narrows a worktree to the agents a filter is about, in that bay', () => {
    expect(mixed.bay).toBe('working');
    const yours = narrowed(mixed, ['unread'], '')!;
    expect([yours.bay, yours.sessions.map((s) => s.key)]).toEqual(['unread', ['u']]);
    expect(narrowed(mixed, ['working'], '')!.sessions.map((s) => s.key)).toEqual(['w']);
    expect(narrowed(mixed, [], '')).toBe(mixed);
  });

  it('narrows to the agents in any of several statuses, in the bay they put it in', () => {
    const both = narrowed(mixed, ['unread', 'working'], '')!;
    expect([both.bay, both.sessions.map((s) => s.key)]).toEqual(['working', ['w', 'u']]);
    const idle = { ...lane([session('i', 'idle', NOW)], pr('open')), id: '/r/idle' };
    expect(narrowed(idle, ['needs', 'working'], '')).toBeNull();
    // A PR status keeps the worktree whole, whatever else is picked.
    expect(narrowed(idle, ['needs', 'review'], '')).toBe(idle);
  });

  it('gives back the same copy for the same worktree and filters, so its row can skip rendering between pushes', () => {
    const first = narrowed(mixed, ['unread', 'working'], '')!;
    expect(narrowed(mixed, ['working', 'unread'], '')).toBe(first);
    expect(narrowed(mixed, ['working'], '')).not.toBe(first);
    expect(narrowed({ ...mixed }, ['unread', 'working'], '')).not.toBe(first);
  });

  it('keeps a worktree whole for its PR; Needs you is only about its agents', () => {
    expect(narrowed(mixed, ['work'], '')).toBe(mixed);
    expect(narrowed(mixed, ['review'], '')).toBeNull();
    expect(narrowed(mixed, ['needs'], '')).toBeNull();
    const failing = { ...lane([session('u', 'unread', NOW)], pr('open', 2)), id: '/r/failing' };
    expect(failing.bay).toBe('unread');
    expect(narrowed(failing, ['needs'], '')).toBeNull();
    expect(narrowed(failing, ['work'], '')).toBe(failing);
    const changes = { ...lane([session('c', 'idle', NOW)], pr('changes')), id: '/r/changes' };
    expect([narrowed(changes, ['review'], ''), narrowed(changes, ['work'], '')]).toEqual([changes, changes]);
    const inReview = { ...lane([session('c', 'idle', NOW)], pr('open')), id: '/r/review' };
    expect(narrowed(inReview, ['review'], '')).toBe(inReview);
    expect(narrowed(inReview, ['work'], '')).toBeNull();
  });
});

describe('inboxCounts', () => {
  it('counts agents, and worktrees for what their PR needs', () => {
    const busy = { ...lane([session('a', 'needs', NOW), session('b', 'working', NOW), session('c', 'working', NOW), session('d', 'unread', NOW)], null), id: '/r/busy' };
    const failing = { ...lane([session('e', 'unread', NOW)], pr('open', 2)), id: '/r/failing' };
    const changes = { ...lane([], pr('changes')), id: '/r/changes' };
    const inReview = { ...lane([], pr('open')), id: '/r/review' };
    // Needs you counts agents alone; the PRs that need work count under PR needs work.
    expect(inboxCounts([busy, failing, changes, inReview])).toEqual({ needs: 1, working: 2, unread: 2, review: 2, work: 2 });
  });
});

describe('a reusable worktree’s earlier work', () => {
  // A reply from before the worktree last took new work, never read; and one of the current work.
  const shipped = { ...session('shipped', 'unread', NOW - DAY), account: 'claude', title: 'Ship it', earlier: true };
  const current = { ...session('current', 'idle', NOW - 60_000), account: 'claude', title: 'Next thing' };
  const l = { ...lane([current], null), sessions: [current, shipped] };

  it('stays out of its worktree’s status and counts', () => {
    expect(relaned(l, l.sessions).bay).toBe('idle');
    expect(inboxCounts([l]).unread).toBe(0);
    expect(narrowed(l, ['unread'], '')).toBeNull();
  });
});

describe('a helper', () => {
  const boss = session('boss', 'idle', NOW - 60_000);
  const helper = (status: Session['status']) => ({ ...session('rev', status, NOW, NOW), helper: { parent: 'boss' } });

  it('stays out of its worktree’s status and counts while it doesn’t need you, as board.rs has it', () => {
    const busy = helper('working');
    const l = { ...lane([boss], null), sessions: [boss, busy] };
    expect(unattended(busy)).toBe(true);
    expect(relaned(l, l.sessions).bay).toBe('idle');
    expect(inboxCounts([l]).working).toBe(0);
    expect(narrowed(l, ['working'], '')).toBeNull();
  });

  it('has a line in its session’s chip’s tooltip saying where it stands since when', () => {
    const g = (status: Session['status'], review: string | null = null) => ({ key: 'k', title: 'Review the diff', status, since: NOW - 3 * 60_000, review });
    expect(helperLine(g('working'), NOW)).toBe('Review the diff · working for 3m');
    expect(helperLine(g('needs'), NOW)).toBe('Review the diff · waits on you, 3m ago');
    expect(helperLine(g('error'), NOW)).toBe('Review the diff · stopped with an error 3m ago');
    expect(helperLine(g('idle', '#204'), NOW)).toBe('Review of #204 · done 3m ago');
    expect(helperLine(g('unread'), NOW)).toBe('Review the diff · done 3m ago');
    // Its card says each part on a line of its own.
    expect([helperName(g('idle', '#204')), helperStands(g('working'), NOW)]).toEqual(['Review of #204', 'working for 3m']);
  });

  it('is in Needs you like any session once it waits on you', () => {
    for (const st of ['needs', 'error'] as const) {
      const asks = helper(st);
      const l = { ...lane([boss], null), sessions: [boss, asks] };
      expect(unattended(asks)).toBe(false);
      expect(relaned(l, l.sessions).bay).toBe('needs');
      expect(inboxCounts([l]).needs).toBe(1);
    }
  });
});

describe('a headless run', () => {
  const boss = session('boss', 'idle', NOW - 60_000);
  const run = (status: Session['status']) => ({ ...session('run', status, NOW, NOW), headless: true, origin: { key: 'boss', how: 'started' as const } });

  it('stays out of its worktree’s status and counts while it doesn’t need you, and works for the session it came from', () => {
    for (const st of ['working', 'idle'] as const) {
      const r = run(st);
      const l = { ...lane([boss], null), sessions: [boss, r] };
      expect(unattended(r)).toBe(true);
        expect(relaned(l, l.sessions).bay).toBe('idle');
      expect(inboxCounts([l]).working).toBe(0);
    }
    expect(workingFor(run('working'))).toBe('boss');
    // Where it came from goes for a run alone: a session you forked isn't working for another.
    expect(workingFor({ ...run('working'), headless: false })).toBeUndefined();
  });

  it('is in Needs you like any session once it waits on a call to allow', () => {
    const asks = run('needs');
    const l = { ...lane([boss], null), sessions: [boss, asks] };
    expect(unattended(asks)).toBe(false);
    expect(relaned(l, l.sessions).bay).toBe('needs');
    expect(inboxCounts([l]).needs).toBe(1);
  });
});

describe('an archived session', () => {
  // Archived while it waited on you: still listed, but out of its worktree's status (board.rs).
  const gone = { ...session('gone', 'needs', NOW), archived: true };
  const current = session('current', 'working', NOW - 60_000);
  const l = { ...lane([current], null), id: '/r/archived', sessions: [current, gone] };

  it('stays out of the status filters and their counts, as it does the bay', () => {
    expect(relaned(l, l.sessions).bay).toBe('working');
    expect(inboxCounts([l])).toEqual({ needs: 0, working: 1, unread: 0, review: 0, work: 0 });
    expect(narrowed(l, ['needs'], '')).toBeNull();
    expect(narrowed(l, ['needs', 'working'], '')!.sessions.map((s) => s.key)).toEqual(['current']);
  });

  it('shows that it is archived as its status, unless it still works, waits on you or failed', () => {
    for (const status of ['idle', 'stopped', 'unread'] as const) expect(archivedShows({ ...session('done', status, NOW), archived: true })).toBe(true);
    for (const status of ['working', 'needs', 'error'] as const) expect(archivedShows({ ...session('going', status, NOW), archived: true })).toBe(false);
    expect(archivedShows(session('kept', 'stopped', NOW))).toBe(false);
  });
});

describe('withoutAccount', () => {
  it('drops the account the chip already shows', () => {
    expect(withoutAccount('`claude` · Fix the test')).toBe('Fix the test');
    expect(withoutAccount('`claude2` is stuck · Fix the test')).toBe('is stuck · Fix the test');
    expect(withoutAccount('`codex` asks for approval · Fix the test')).toBe('asks for approval · Fix the test');
    expect(withoutAccount('Checks failing on #7')).toBe('Checks failing on #7');
  });
});

describe('sessionHeadline', () => {
  const base = session('a', 'needs', NOW);
  const s = (over: Partial<Session>): Session => ({ ...base, account: 'claude2', harness: 'claude', title: 'Fix the test', excerpt: null, ...over });

  it('names the session on every status, as the engine does', () => {
    expect(sessionHeadline(s({ need: 'approval', excerpt: 'Bash · `rm -rf build`' }))[0]).toBe('`claude2` is waiting for approval · Fix the test');
    expect(sessionHeadline(s({ harness: 'codex', need: 'approval', excerpt: 'Bash · `make`' }))[0]).toBe('`claude2` asks for approval · Fix the test');
    expect(sessionHeadline(s({ harness: 'antigravity', need: 'approval', excerpt: 'Run command · `make`' }))[0]).toBe('`claude2` asks for approval · Fix the test');
    expect(sessionHeadline(s({}))).toEqual(['`claude2` needs you · Fix the test', null]);
    expect(sessionHeadline(s({ status: 'error', excerpt: 'API error' }))[0]).toBe('`claude2` stopped with an error · Fix the test');
  });

  it('leaves a finished turn its title alone, which its glyph and bay already say finished', () => {
    expect(sessionHeadline(s({ status: 'unread', excerpt: 'Pushed the fix' }))).toEqual(['`claude2` · Fix the test', 'Pushed the fix']);
  });

  it('says a session whose reply asks you something asks you, not that it waits for approval', () => {
    expect(sessionHeadline(s({ asks: true, need: 'reply', excerpt: 'Asks you · Want the PR?' }))).toEqual(['`claude2` asks you · Fix the test', 'Want the PR?']);
    // A question held through the plugin, which what you type doesn't answer.
    expect(sessionHeadline(s({ asks: false, need: 'question', excerpt: 'Asks you · Which color?' }))).toEqual(['`claude2` asks you · Fix the test', 'Which color?']);
  });

  it('says a session holding another session’s message holds it, and whose', () => {
    expect(sessionHeadline(s({ need: 'message', excerpt: 'Held message from “Review 1021”' }))).toEqual(['`claude2` holds a message for you · Fix the test', 'from “Review 1021”']);
  });
});

describe('setting a session aside for its side conversation', () => {
  const s = (over: Partial<Session>): Session => ({ ...session('a', 'needs', NOW), ...over });

  it('is for one that needs you for something marking it seen doesn’t settle', () => {
    expect(asideable(s({ need: 'question' }))).toBe(true);
    expect(asideable(s({ need: 'approval' }))).toBe(true);
    // A reply that asks you something is marked seen instead, which the answer brings back.
    expect(asideable(s({ asks: true, need: 'reply' }))).toBe(false);
    expect(asideable(s({ status: 'unread' }))).toBe(false);
    expect(asideable(s({ status: 'working' }))).toBe(false);
    expect(asideable(s({ aside: NOW }))).toBe(false);
    expect(asideable(s({ archived: true }))).toBe(false);
  });

  it('labels it on the side, and heads it as waiting on that', () => {
    const aside = s({ need: 'question', aside: NOW, account: 'claude2', title: 'Restore test', excerpt: 'Asking on the side · Are we restoring for real?' });
    expect(sessionFlag(aside)).toMatchObject({ label: 'On the side' });
    expect(sessionHeadline(aside)).toEqual(['`claude2` waits on its side conversation · Restore test', 'Are we restoring for real?']);
  });
});

describe('sessionFlag', () => {
  const base = session('a', 'needs', NOW);
  const s = (over: Partial<Session>): Session => ({ ...base, account: 'claude2', harness: 'claude', title: 'Fix the test', excerpt: null, ...over });
  const flag = (over: Partial<Session>) => sessionFlag(s(over))?.label ?? null;

  it('labels what a session waits on you for, which its headline said before its title', () => {
    expect(flag({ need: 'approval', excerpt: 'Bash · `rm -rf build`' })).toBe('Needs approval');
    expect(flag({ harness: 'codex', need: 'approval', excerpt: 'Run · `make`' })).toBe('Needs approval');
    expect(flag({ harness: 'opencode', need: 'approval', excerpt: 'Bash · `npm install`' })).toBe('Needs approval');
    expect(flag({ harness: 'antigravity', need: 'approval', excerpt: 'Run command · `rm -rf build`' })).toBe('Needs approval');
    expect(flag({ asks: true, need: 'reply', excerpt: 'Asks you · Want the PR?' })).toBe('Asks you');
    // A question held through the plugin, which what you type doesn't answer.
    expect(flag({ need: 'question', excerpt: 'Asks you · Which color?' })).toBe('Asks you');
    expect(flag({ need: 'message', excerpt: 'Held message from “Review 1021”' })).toBe('Message');
    expect(flag({ stalledSince: NOW - 3_600_000, need: 'stuck', excerpt: 'No activity for {for:1}' })).toBe('Stuck');
    expect(sessionFlag(s({ status: 'error', excerpt: 'API error' }))).toMatchObject({ label: 'Error', tone: 'bad' });
  });

  it('says a lost connection ended its turn, and whether Codealong carries it on', () => {
    const lost = s({ status: 'unread', excerpt: "API Error: Can't reach the API server — check your internet or DNS (ENOTFOUND)", connectionLost: { at: NOW - 60_000, continues: true } });
    expect(sessionFlag(lost)).toMatchObject({ label: 'Network error', tone: 'warn' });
    // A Mac from before API errors says only that the connection was lost.
    expect(apiErrorWords({ connectionLost: { at: NOW, continues: true } })).toBe('Its last turn ended because it couldn’t reach its API: the machine slept, or the network dropped. Codealong tells it to carry on once the API can be reached again.');
    expect(apiErrorWords({ connectionLost: { at: NOW } })).toBe('Its last turn ended because it couldn’t reach its API: the machine slept, or the network dropped. Send it something to try again.');
    // Its harness's words where it said them.
    const refused = { connectionLost: { at: NOW, continues: true }, apiError: { at: NOW, said: 'Connection refused — a firewall or proxy may be blocking it (ECONNREFUSED)' } };
    expect(apiErrorWords(refused, true)).toBe('Its last turn ended on an API error: Connection refused — a firewall or proxy may be blocking it (ECONNREFUSED). Codealong tells it to carry on once the API can be reached again.');
    // Carried on, it's working: nothing to flag.
    expect(sessionFlag({ ...lost, status: 'working', excerpt: null })).toBeNull();
    expect(endedOnApiError({ ...lost, status: 'working' })).toBe(false);
  });

  it('says what an API error that ended its turn said, and offers to try again', () => {
    const errored = s({ status: 'unread', excerpt: 'API Error: 529 Overloaded.', apiError: { at: NOW - 60_000, said: '529 Overloaded. This is a server-side issue, usually temporary.' } });
    expect(endedOnApiError(errored)).toBe(true);
    expect(sessionFlag(errored)).toMatchObject({ label: 'API error', tone: 'warn' });
    expect(apiErrorWords(errored)).toBe('Its last turn ended on an API error: 529 Overloaded. This is a server-side issue, usually temporary. Send it something to try again.');
    // The button beside it says how it goes on.
    expect(apiErrorWords(errored, true)).toBe('Its last turn ended on an API error: 529 Overloaded. This is a server-side issue, usually temporary.');
    expect(sessionFlag({ ...errored, status: 'working', excerpt: null })).toBeNull();
    // One its harness calls an error (Antigravity's) stays Error, its words on hover.
    expect(sessionFlag({ ...errored, status: 'error' })).toMatchObject({ label: 'Error', tone: 'bad', title: apiErrorWords(errored) });
  });

  it('says a sign-in turned down ended its turn, and who carries it on', () => {
    const out = s({ status: 'unread', excerpt: 'OAuth token revoked · Please run /login', signedOut: { at: NOW - 60_000, said: 'OAuth token revoked · Please run /login', continues: true } });
    expect(endedSignedOut(out)).toBe(true);
    expect(endedOnApiError(out)).toBe(false);
    expect(sessionFlag(out)).toMatchObject({ label: 'Signed out', tone: 'bad' });
    expect(signedOutWords(out)).toBe('Its last turn ended because claude2’s sign-in was turned down: OAuth token revoked · Please run /login. Codealong tells it to carry on once the account is signed in again, which often comes right by itself in a minute or two.');
    // One Codealong won't carry on is yours to send on, signed in from its chip, or its button.
    const left = { ...out, signedOut: { at: NOW - 60_000, said: 'Login expired · Please run /login.' } };
    expect(signedOutWords(left)).toBe('Its last turn ended because claude2’s sign-in was turned down: Login expired · Please run /login. Sign in to it from its chip in the usage bar, then send it something to go on.');
    expect(signedOutWords(left, true)).toBe('Its last turn ended because claude2’s sign-in was turned down: Login expired · Please run /login. Once you’ve signed in, send it something to go on.');
    // One on another Mac signs in there, not from this Mac's usage bar.
    expect(signedOutWords({ ...left, key: '@ab12:claude:claude2:1' })).toMatch(/ Sign in to it on the Mac it runs on, then send it something to go on\.$/);
    // Carried on, it's working: nothing to flag.
    expect(sessionFlag({ ...out, status: 'working', excerpt: null })).toBeNull();
    expect(endedSignedOut({ ...out, status: 'working' })).toBe(false);
  });

  it('says a turn was cut off, as news until seen and as a flag after', () => {
    const cut = s({ status: 'error', cutOff: NOW - 60_000, excerpt: 'running `yarn test`' });
    expect(sessionFlag(cut)).toMatchObject({ label: 'Cut off', tone: 'bad' });
    expect(sessionHeadline(cut)).toEqual(['`claude2` was cut off · Fix the test', 'running `yarn test`']);
    expect(sessionFlag({ ...cut, status: 'stopped' })).toMatchObject({ label: 'Cut off' });
    expect(cutOffWords()).toBe('Its last turn was cut off partway: what ran it ended (its terminal closed, Codealong or the machine restarted, or it was killed). Resume it, or send it something, to carry on.');
    expect(cutOffWords(true)).toBe('Its last turn was cut off partway: what ran it ended (its terminal closed, Codealong or the machine restarted, or it was killed).');
    // Resumed, it's working: nothing to flag.
    expect(sessionFlag({ ...cut, status: 'working' })).toBeNull();
    // Read and left as it is, it's marked seen as a finished turn is; another error isn't.
    expect(seenable(cut)).toBe(true);
    expect(seenable({ ...cut, cutOff: undefined })).toBe(false);
  });

  it('says why a turn ended badly in a few words, for its banner', () => {
    expect(endedPhrase(s({}), 'cut-off')).toBe('Cut off partway');
    expect(endedPhrase(s({}), 'signed-out')).toBe('Signed out');
    expect(endedPhrase(s({ apiError: { said: 'Overloaded.', at: NOW } }), 'api')).toBe('API error: Overloaded');
    expect(endedPhrase(s({}), 'api')).toBe('Couldn’t reach its API');
  });

  it('says which usage limit stopped a session, when it lifts and where it could go on', () => {
    const limit = { meter: 'week', resetsAt: NOW + 3 * 3_600_000, spendCapped: true, at: NOW - 60_000, moveTo: 'claude' };
    const stopped = s({ status: 'error', limit, excerpt: 'You’ve hit your monthly spend limit' });
    expect(sessionFlag(stopped)).toMatchObject({ label: 'Limit', tone: 'bad' });
    expect(sessionHeadline(stopped)).toEqual(['`claude2` hit its usage limit · Fix the test', 'You’ve hit your monthly spend limit']);
    expect(limitWords('claude2', limit, NOW)).toBe('It stopped at claude2’s weekly limit, with no extra usage to carry it. It lifts in 3h. claude has room: move it there to go on now.');
    // Its banner says which and when in a few words, the sentence under the pointer.
    expect(limitPhrase(limit, NOW)).toBe('Weekly limit · lifts in 3h');
    expect(limitPhrase({ ...limit, meter: 'session', resetsAt: NOW - 1 }, NOW)).toBe('5-hour limit · lifted');
    expect(limitPhrase({ ...limit, meter: 'model:Opus', resetsAt: null }, NOW)).toBe('Weekly Opus limit');
    // Beside a button that offers the move, the move goes unsaid.
    expect(limitWords('claude2', { ...limit, spendCapped: false, meter: 'session' }, NOW, true)).toBe('It stopped at claude2’s 5-hour limit. It lifts in 3h.');
    expect(limitWords('claude2', { ...limit, meter: 'model:Opus', spendCapped: false, resetsAt: null, moveTo: null }, NOW)).toBe('It stopped at claude2’s weekly Opus limit. No other account has room.');
    expect(limitWords('claude2', { ...limit, spendCapped: false, resetsAt: NOW - 1 }, NOW)).toBe('It stopped at claude2’s weekly limit. It has lifted since: send it something to go on.');
    // Codealong carrying it on once it lifts says so, with the 3m grace countdown while it waits;
    // once grace passes, it no longer promises an automatic retry (Continuer may have given up).
    expect(limitWords('claude2', { ...limit, spendCapped: false, continues: true }, NOW, true)).toBe('It stopped at claude2’s weekly limit. It lifts in 3h, and Codealong tells it to carry on then.');
    expect(limitWords('claude2', { ...limit, spendCapped: false, continues: true, resetsAt: NOW - 150_000 }, NOW)).toBe('It stopped at claude2’s weekly limit. It has lifted since: Codealong carries it on in <1m.');
    expect(limitWords('claude2', { ...limit, spendCapped: false, continues: true, resetsAt: NOW - LIMIT_CARRY_ON_GRACE_MS }, NOW)).toBe('It stopped at claude2’s weekly limit. It has lifted since: send it something to go on.');
    // Grace window matches reconnect::LIFTED_GRACE_MS in the engine.
    const graceMatch = /pub\(crate\) const LIFTED_GRACE_MS: i64 = ([\d_\s*]+);/.exec(reconnectRs);
    expect(graceMatch).not.toBeNull();
    const rustGraceMs = graceMatch![1].split('*').reduce((n, part) => n * Number(part.trim().replaceAll('_', '')), 1);
    expect(LIMIT_CARRY_ON_GRACE_MS).toBe(rustGraceMs);
    // A harness that can't move a session to another account says nothing of other accounts.
    expect(limitWords('antigravity', { ...limit, meter: null, spendCapped: false, moveTo: null }, NOW, false, false)).toBe('It stopped at antigravity’s usage limit. It lifts in 3h.');
    // Seen, it rests with the limit still said; tried again, it's working and says nothing of it.
    expect(flag({ status: 'idle', limit })).toBe('Limit');
    expect(flag({ status: 'working', limit })).toBeNull();
  });

  it('leaves out what the glyph and bay already say', () => {
    expect(flag({})).toBeNull();
    for (const status of ['working', 'unread', 'idle', 'stopped'] as const) expect(flag({ status, excerpt: 'Pushed the fix' })).toBeNull();
  });
});

describe('closable', () => {
  const live = (over: Partial<Session>): Session => ({ ...session('claude:c:1', 'idle', NOW), live: true, surface: 'cli', pid: 42, attachCommand: null, ...over });

  it('offers Close for terminals and background jobs running here', () => {
    expect(closable(live({}))).toBe(true);
    expect(closable(live({ pid: null, attachCommand: 'claude attach 6e07c149' }))).toBe(true);
  });

  it('leaves out what has no terminal of its own, or runs elsewhere', () => {
    expect(closable(live({ live: false }))).toBe(false);
    expect(closable(live({ surface: 'app' }))).toBe(false);
    expect(closable(live({ hosted: true }))).toBe(false);
    expect(closable(live({ pid: null }))).toBe(false);
    expect(closable(live({ key: '@ab12:claude:c:1' }))).toBe(false);
  });
});

describe('stoppable', () => {
  const running = (over: Partial<Session>): Session => ({ ...session('claude:c:1', 'working', NOW), live: true, ...over });

  it('offers Stop where the engine says it can reach the turn', () => {
    expect(stoppable(running({ stoppable: true }))).toBe(true);
    expect(stoppable(running({}))).toBe(false);
  });

  it('still offers it for a working session Codealong runs on a Mac from before', () => {
    expect(stoppable(running({ hosted: true }))).toBe(true);
    expect(stoppable(running({ hosted: true, status: 'idle' }))).toBe(false);
  });
});

describe('homeOf and liveOrLatest', () => {
  const own = { ...session('k', 'idle', NOW), live: false };
  const visit = { ...own, visitor: 'worked here' };
  const lanes = [fx.lane({ id: '/other', sessions: [visit] }), fx.lane({ id: '/r', sessions: [own] })];

  it('finds a session where it runs, not where it visits', () => {
    expect(homeOf(lanes, 'k')?.lane.id).toBe('/r');
    expect(homeOf(lanes, 'gone')).toBeNull();
    expect(homeOf(lanes, null)).toBeNull();
  });

  it('picks the running session, else the latest', () => {
    const at = (key: string, live: boolean, t: number) => ({ session: { ...session(key, 'idle', t), live } });
    expect(liveOrLatest([at('a', false, 3), at('b', true, 1), at('c', false, 2)])?.session.key).toBe('b');
    expect(liveOrLatest([at('a', false, 1), at('b', false, 3)])?.session.key).toBe('b');
    expect(liveOrLatest([])).toBeNull();
  });
});

describe('sessionPrs', () => {
  const s = { ...session('k', 'idle', NOW), branch: 'fix' };
  const item = (number: number, keys: string[]): PrItem => fx.prItem({ number, url: `u/${number}`, sessions: keys.map((key) => ({ key, lane: '/r' })) });
  const onBranch = (branch: string, p: Pr | null) => ({ ...lane([s], p), branch });

  it('lists the PRs the session worked on, in the board’s order', () => {
    const prs = [item(9, ['other']), item(8, ['k']), item(5, ['other', 'k'])];
    expect(sessionPrs(prs, onBranch('fix', pr('open')), s).map((p) => p.number)).toEqual([8, 5]);
  });

  it('gives the board’s own PR, so a chip of it says how far a merged one has gone', () => {
    const deployed = fx.prItem({ number: 10, url: 'u/10', state: 'merged', deploy: { state: 'deployed', environment: 'production' }, sessions: [{ key: 'k', lane: '/r' }] });
    const [chip] = sessionPrs([deployed], onBranch('fix', pr('merged')), s);
    expect(chipWord(chip)).toBe('Deployed');
  });

  it('falls back to its worktree’s PR on the same branch, and only then', () => {
    expect(sessionPrs([item(9, ['other'])], onBranch('fix', pr('open')), s).map((p) => p.number)).toEqual([7]);
    expect(sessionPrs([], onBranch('main', pr('open')), s)).toEqual([]);
    expect(sessionPrs([], onBranch('fix', null), s)).toEqual([]);
    expect(sessionPrs([], onBranch('fix', pr('open')), { ...s, branch: null }).map((p) => p.number)).toEqual([7]);
  });

  it('includes open viaHelper PRs, omits ended viaHelper PRs, and puts open PRs before ended ones', () => {
    const directMerged = fx.prItem({ number: 10, url: 'u/10', state: 'merged', sessions: [{ key: 'k', lane: '/r' }] });
    const helperOpen = fx.prItem({ number: 11, url: 'u/11', state: 'open', sessions: [{ key: 'h', lane: '/w' }, { key: 'k', lane: '/r', viaHelper: true }] });
    const helperMerged = fx.prItem({ number: 12, url: 'u/12', state: 'merged', sessions: [{ key: 'h', lane: '/w' }, { key: 'k', lane: '/r', viaHelper: true }] });
    const helperClosed = fx.prItem({ number: 13, url: 'u/13', state: 'closed', sessions: [{ key: 'h', lane: '/w' }, { key: 'k', lane: '/r', viaHelper: true }] });
    expect(sessionPrs([directMerged, helperMerged, helperClosed, helperOpen], onBranch('main', null), s).map((p) => p.number)).toEqual([11, 10]);
  });

  it('lists a PR that the Mac a session runs on says it worked on, which this Mac’s records can’t see', () => {
    // It opened Northwind/App#12 on its own Mac from a fork that checkout has no remote for, so
    // its worktree has no PR there, and only that Mac's records link it (the devices view's
    // `prSessions`, keyed in lowercase). This Mac lists the PR with none of its own sessions.
    const there = { ...session('@mini:k', 'needs', NOW), branch: 'fix' };
    const listedHere = fx.prItem({ repoSlug: 'Northwind/App', number: 12, sessions: [] });
    const elsewhere = { 'northwind/app#12': [{ key: '@mini:k', lane: '@mini:/r', primary: 'opened' as const }] };
    expect(sessionPrs([listedHere], onBranch('fix', null), there, elsewhere).map((p) => p.number)).toEqual([12]);
    expect(sessionPrs([listedHere], onBranch('fix', null), there)).toEqual([]);
    expect(sessionPrs([listedHere], onBranch('fix', null), s, elsewhere)).toEqual([]);
  });

  it('lists the open PR of a helper of a bot on another Mac, which that Mac links to the bot', () => {
    // A bot on its own Mac's default branch has a helper open Northwind/App#14 from a worktree of
    // its own: that Mac lists the bot on it only through the helper (`viaHelper`, peerfeed.rs
    // `PrCard::helper_parents`), as its own header shows it, while it's open.
    const bot = { ...session('@mini:bot', 'working', NOW), branch: 'main' };
    const elsewhere = { 'northwind/app#14': [{ key: '@mini:h', lane: '@mini:/w', primary: 'opened' as const }, { key: '@mini:bot', lane: '@mini:/r', viaHelper: true }] };
    const open = fx.prItem({ repoSlug: 'Northwind/App', number: 14, state: 'open', sessions: [] });
    expect(sessionPrs([open], onBranch('main', null), bot, elsewhere).map((p) => p.number)).toEqual([14]);
    expect(sessionPrs([{ ...open, state: 'merged' }], onBranch('main', null), bot, elsewhere)).toEqual([]);
  });

  it('keeps the worktree’s PR of a session on another Mac when this Mac doesn’t list it', () => {
    // That Mac links it to merged #11, which this Mac lists, and its worktree there has open #12,
    // which this Mac hasn't read.
    const there = { ...session('@mini:k', 'needs', NOW), branch: 'fix' };
    const merged = fx.prItem({ number: 11, url: 'u/11', state: 'merged', sessions: [] });
    const open = fx.prItem({ number: 12, url: 'u/12', sessions: [] });
    const linked = (...ns: number[]) => Object.fromEntries(ns.map((n) => [`${merged.repoSlug}#${n}`.toLowerCase(), [{ key: '@mini:k', lane: '@mini:/r', primary: 'opened' as const }]]));
    const worktree = onBranch('fix', { ...pr('open'), number: 12, url: 'u/12' });
    expect(sessionPrs([merged], worktree, there, linked(11)).map((p) => p.number)).toEqual([12, 11]);
    // Listed and linked here too, it's there once.
    expect(sessionPrs([merged, open], worktree, there, linked(11, 12)).map((p) => p.number)).toEqual([12, 11]);
    // Listed, with no link to the session: it didn't work on it, as before.
    expect(sessionPrs([merged, open], worktree, there, linked(11)).map((p) => p.number)).toEqual([11]);
  });
});

describe('rowPrsOf', () => {
  const mkPr = (number: number, state: Pr['state'] = 'open'): Pr => ({ ...pr(state), number, url: `u/${number}` });

  it('shows open board/helper PRs on rows without a worktree PR and deduplicates with lane.pr', () => {
    const open1 = mkPr(11, 'open');
    const open2 = mkPr(12, 'approved');
    const mergedLane = mkPr(7, 'merged');
    expect(rowPrsOf(lane([], null), [open1, open2]).map((p) => p.number)).toEqual([11, 12]);
    // Same URL as lane.pr is deduplicated; merged lane.pr still shows on its own worktree.
    expect(rowPrsOf(lane([], open1), [open1, open2]).map((p) => p.number)).toEqual([11, 12]);
    expect(rowPrsOf(lane([], mergedLane), undefined).map((p) => p.number)).toEqual([7]);
    // Under a worktree heading, lane.pr stays on the heading while helper PRs from other worktrees still show.
    expect(rowPrsOf(lane([], open1), [open1, open2], true).map((p) => p.number)).toEqual([12]);
    expect(rowPrsOf(lane([], open1), undefined, true)).toEqual([]);
  });
});

describe('branchLabel', () => {
  it('is the branch, or the commit a detached HEAD is at', () => {
    expect(branchLabel({ branch: 'fix-build', detached: null })).toBe('fix-build');
    expect(branchLabel({ branch: null, detached: '1a2b3c4' })).toBe('detached @ 1a2b3c4');
    // The branch wins where git gave both.
    expect(branchLabel({ branch: 'main', detached: '1a2b3c4' })).toBe('main');
  });

  it('is nothing until git has said', () => {
    expect(branchLabel({ branch: null, detached: null })).toBeNull();
  });
});

describe('holdsReusable', () => {
  const own = fx.session({ ownWorktree: '/r/app/.claude/worktrees/brave-otter' });
  const at = (path: string, over: Partial<Lane> = {}) => fx.lane({ id: path, path, reuse: 'free', ...over });

  it('is a session whose own worktree is reused, as idle.rs has it', () => {
    expect(holdsReusable([at('/r/app'), at(own.ownWorktree!)], own)).toBe(true);
    expect(holdsReusable([at('/r/app'), at(own.ownWorktree!, { reuse: null })], own)).toBe(false);
    // The main checkout is reusable by itself, which says nothing of a worktree's.
    expect(holdsReusable([at('/r/app')], own)).toBe(false);
    expect(holdsReusable([at('/r/app')], { ...own, ownWorktree: undefined })).toBe(false);
  });

  it('goes by the worktrees of the device the session is on', () => {
    const mini = at(own.ownWorktree!, { device: { short: 'mini', name: 'Mini' } as Lane['device'] });
    expect(holdsReusable([mini], own)).toBe(false);
    expect(holdsReusable([mini], { ...own, key: '@mini:claude:claude:s1' })).toBe(true);
  });
});

describe('exitsItsOwnWay', () => {
  // A Claude Code session started with --worktree, idle at its prompt in a terminal here.
  const own = fx.session({ live: true, pid: 42, ownWorktree: '/r/app/.claude/worktrees/brave-otter' });

  it('is a running terminal session holding its own worktree, with nothing under way', () => {
    expect(exitsItsOwnWay(own)).toBe(true);
    expect(exitsItsOwnWay({ ...own, status: 'needs', asks: true })).toBe(true);
    expect(exitsItsOwnWay({ ...own, ownWorktree: undefined })).toBe(false);
  });

  it('is not while what it types would be taken for something else, as idle.rs has it', () => {
    expect(exitsItsOwnWay({ ...own, status: 'working' })).toBe(false);
    expect(exitsItsOwnWay({ ...own, background: 'npm run dev' })).toBe(false);
    // Nor while its reply asks you something and the agents its turn left run on.
    expect(exitsItsOwnWay({ ...own, status: 'needs', asks: true, agents: ['Draft the release notes'] })).toBe(false);
    expect(exitsItsOwnWay({ ...own, status: 'needs' })).toBe(false);
  });

  it('is not for one without a terminal of its own here', () => {
    expect(exitsItsOwnWay({ ...own, attachCommand: 'claude attach 5' })).toBe(false);
    expect(exitsItsOwnWay({ ...own, surface: 'app' })).toBe(false);
    expect(exitsItsOwnWay({ ...own, live: false })).toBe(false);
    expect(exitsItsOwnWay({ ...own, key: '@mini:claude:claude:s1' })).toBe(false);
  });
});

describe('waitsInBackground', () => {
  // A turn that ended with `gh pr checks --watch` left running waits on it, and is drawn so.
  const waiting = fx.session({ status: 'working', background: 'gh pr checks 1151 --watch' });
  const busy = fx.session({ key: 'b', status: 'working' });

  it('is a working session with a command left running in the background', () => {
    expect(waitsInBackground(waiting)).toBe(true);
    expect(waitsInBackground({ ...waiting, background: '' })).toBe(true);
    expect(waitsInBackground(busy)).toBe(false);
    expect(waitsInBackground({ ...waiting, status: 'idle' })).toBe(false);
  });

  it('is a working session whose turn ended with agents left running', () => {
    const agents = fx.session({ status: 'working', agents: ['Draft the release notes', ''] });
    expect(waitsInBackground(agents)).toBe(true);
    expect(waitsInBackground({ ...agents, agents: [] })).toBe(false);
    expect(waitsInBackground({ ...agents, status: 'needs' })).toBe(false);
  });

  it('is a working session waiting on a command you ran for it, not on one its agent waits on mid-turn', () => {
    const yours = fx.session({ status: 'working', running: { terminal: 'Codealong', command: 'npm test', yours: true } });
    expect(waitsInBackground(yours)).toBe(true);
    expect(waitsInBackground({ ...yours, running: { terminal: 'Rex', command: 'npm test' } })).toBe(false);
  });

  it('is a worktree whose working sessions all wait', () => {
    expect(laneWaits(fx.lane({ glyph: 'working', sessions: [waiting] }))).toBe(true);
    expect(laneWaits(fx.lane({ glyph: 'working', sessions: [waiting, busy] }))).toBe(false);
    expect(laneWaits(fx.lane({ glyph: 'needs', sessions: [waiting] }))).toBe(false);
  });
});

describe('a session’s side conversations under it', () => {
  const glance = (id: string, running: boolean): SideGlance => ({ id, question: id, asked: 1, running, open: running, startedAt: NOW, lastAt: NOW });
  const list = [glance('answering', true), glance('answered', false)];

  it('lists the one answering, as a helper at work is, and every one where you asked', () => {
    expect(sidesListed(list, 'a', new Set()).map((g) => g.id)).toEqual(['answering']);
    expect(sidesListed(list, 'a', new Set([sidesShownKey('a')])).map((g) => g.id)).toEqual(['answering', 'answered']);
    // Asking for another session's, or for this one's helpers, lists no more of them.
    expect(sidesListed(list, 'a', new Set([sidesShownKey('b'), 'a'])).map((g) => g.id)).toEqual(['answering']);
    expect(sidesListed(undefined, 'a', new Set([sidesShownKey('a')]))).toEqual([]);
  });
});

describe('folding what’s listed in full under a session', () => {
  // `n` of them idle, then one in each of `more`.
  const count = (n: number, ...more: Session['status'][]) => {
    const each = [...Array.from({ length: n }, () => ({ status: 'idle' as const })), ...more.map((status) => ({ status }))];
    return { count: each.length, each };
  };
  const counts = {
    // One at work and one waiting on you stay; so does one with a turn to see.
    helpers: (k: string) => (k === 'boss' ? count(6, 'working', 'needs', 'unread') : k === 'helper' ? count(2) : undefined),
    // Only the one waiting on you stays.
    runs: (k: string) => (k === 'boss' ? count(36, 'working', 'working', 'working', 'error') : undefined),
    sides: (k: string) => (k === 'boss' ? count(5, 'working') : undefined),
  };
  const members = [
    { key: 'boss', title: 'The boss' },
    { key: 'helper', title: 'Review PR 7' },
  ];

  it('offers a way back from each kind listed in full, saying how many leave the list', () => {
    const shown = new Set(['boss', runsShownKey('boss'), sidesShownKey('boss'), 'helper']);
    const folds = foldsOf(members, shown, counts);
    expect(folds.map((f) => [f.kind, f.key, f.hides])).toEqual([
      ['helpers', 'boss', 6],
      ['runs', 'boss', 39],
      ['sides', 'boss', 5],
      ['helpers', 'helper', 2],
    ]);
    expect(folds.map((f) => foldWords(f, f.key === 'boss'))).toEqual(['Hide 6 finished helpers', 'Hide 39 headless runs', 'Hide 5 answered side conversations', 'Hide 2 finished helpers of Review PR 7']);
  });

  it('counts a snoozed helper among the ones it hides, and says how many are snoozed', () => {
    const later = NOW + 60_000;
    const helpers = (k: string) => (k === 'boss' ? { count: 3, each: [{ status: 'working' as const, snoozedUntil: later }, { status: 'needs' as const, snoozedUntil: later }, { status: 'idle' as const }] } : undefined);
    const [fold] = foldsOf(members, new Set(['boss']), { ...counts, helpers });
    expect([fold.hides, fold.snoozed]).toEqual([2, 1]);
    // In a bot's family one stays listed only while it wants you, snoozed or not: the one asking
    // stays, and the one at work goes with the finished one, which the fold says.
    const bot = { ...members[0], bot: { id: 'b-1', slug: 'b', name: 'B', n: 1, current: true } };
    const [underBot] = foldsOf([bot, members[1]], new Set(['boss']), { ...counts, helpers });
    expect([underBot.hides, underBot.snoozed, underBot.working]).toEqual([2, 0, 1]);
    expect(foldWords(underBot, true)).toBe('Hide 2 working and finished helpers');
  });

  it('lists a bot’s helpers only while they want you, and a session it started keeps its own at work', () => {
    const bot = { key: 'boss', title: 'Triage', bot: { id: 'b-1', slug: 'b', name: 'B', n: 1, current: true } };
    const started = { key: 'mine', title: 'Started by the bot' };
    const worker = { key: 'worker', title: 'A worker', helper: { parent: 'boss', yours: false } };
    const atWork = (n: number) => ({ count: n, each: Array.from({ length: n }, () => ({ status: 'working' as const })) });
    const helpers = (k: string) => (k === 'boss' ? count(0, 'working', 'working', 'needs', 'unread') : k === 'mine' || k === 'worker' ? atWork(2) : undefined);
    const folds = foldsOf([bot, started, worker] as Parameters<typeof foldsOf>[0], new Set(['boss', 'mine', 'worker']), { ...counts, helpers });
    // Under the bot and its worker, the ones at work leave; under the session it started, none do.
    expect(folds.map((f) => [f.key, f.hides, f.working])).toEqual([
      ['boss', 2, 2],
      ['worker', 2, 2],
    ]);
    expect(folds.map((f) => foldWords(f, f.key === 'boss'))).toEqual(['Hide 2 working helpers', 'Hide 2 working helpers of A worker']);
    // A helper at work that a row under it holds in the list isn't one the fold puts away.
    const held = { key: 'held', title: 'Holds one', helper: { parent: 'boss', yours: false } };
    const asking = { key: 'asking', title: 'Asks you', helper: { parent: 'held', yours: false } };
    const holding = { ...counts, helpers: (k: string) => (k === 'boss' ? { count: 1, each: [{ key: 'held', status: 'working' as const }] } : k === 'held' ? { count: 1, each: [{ key: 'asking', status: 'needs' as const }] } : undefined) };
    expect(foldsOf([bot, held, asking] as Parameters<typeof foldsOf>[0], new Set(['boss']), holding)).toEqual([]);
    // Nor one at work that the panel shows, which stays listed while it's open (asked 2026-12-17),
    // unless a search is on.
    const open = { ...counts, helpers: (k: string) => (k === 'boss' ? { count: 1, each: [{ key: 'held', status: 'working' as const }] } : undefined) };
    const opened = (heldKey: string | null, searching = false) => foldsOf([bot, held] as Parameters<typeof foldsOf>[0], new Set(['boss']), open, searching, heldKey).map((f) => [f.key, f.hides]);
    expect(opened('held')).toEqual([]);
    expect(opened(null)).toEqual([['boss', 1]]);
    expect(opened('held', true)).toEqual([['boss', 1]]);
    // Nor one open at rest, which its bot's rows leave out once they don't list all its helpers.
    for (const status of ['idle', 'stopped'] as const) {
      const resting = { ...counts, helpers: (k: string) => (k === 'boss' ? { count: 1, each: [{ key: 'held', status }] } : undefined) };
      expect(foldsOf([bot, held] as Parameters<typeof foldsOf>[0], new Set(['boss']), resting, false, 'held').map((f) => [f.key, f.hides])).toEqual([['boss', 1]]);
    }
    // While a search lists them all, the way back says what it keeps.
    const wanted = { ...counts, helpers: (k: string) => (k === 'boss' ? count(0, 'needs') : undefined) };
    expect(foldsOf([bot], new Set(['boss']), wanted, true).map((f) => foldWords(f, true))).toEqual(['List only the helpers waiting on you']);
  });

  it('says a bot’s helper is listed only while it asks you, stopped with an error, or has a turn to read', () => {
    expect((['needs', 'error', 'unread'] as const).map((status) => botHelperListed({ status }))).toEqual([true, true, true]);
    expect((['working', 'idle', 'stopped'] as const).map((status) => botHelperListed({ status }))).toEqual([false, false, false]);
    // Set aside for its side conversation, it's with what works, so it rides on the chip too.
    expect(botHelperListed({ status: 'needs', aside: NOW })).toBe(false);
    // Snoozed, it's still listed while it asks, as the bot listed it before.
    expect(botHelperListed({ status: 'needs', snoozedUntil: NOW + 60_000 })).toBe(true);
  });

  it('names what a fold or menu hides, at work, snoozed and finished', () => {
    expect(helpersAwayWord(3, 0)).toBe('finished');
    expect(helpersAwayWord(3, 3)).toBe('snoozed');
    expect(helpersAwayWord(3, 1)).toBe('snoozed and finished');
    expect(helpersAwayWord(3, 0, 3)).toBe('working');
    expect(helpersAwayWord(3, 0, 1)).toBe('working and finished');
    expect(helpersAwayWord(3, 1, 1)).toBe('working, snoozed and finished');
  });

  it('offers none where nothing is listed in full, or there are none of the kind', () => {
    expect(foldsOf(members, new Set(), counts)).toEqual([]);
    expect(foldsOf(members, new Set([sidesShownKey('helper'), runsShownKey('helper')]), counts)).toEqual([]);
  });

  it('offers none where folding would take none away, until one would', () => {
    // Every helper listed in full is at work, waiting on you or with a turn to see: they'd all stay.
    const atWork = { ...counts, helpers: (k: string) => (k === 'boss' ? count(0, 'working', 'needs', 'unread') : undefined) };
    expect(foldsOf(members, new Set(['boss']), atWork)).toEqual([]);
    // One finishes: listing them all is still asked for, and now there's one to put away.
    const oneDone = { ...counts, helpers: (k: string) => (k === 'boss' ? count(1, 'working', 'needs') : undefined) };
    expect(foldsOf(members, new Set(['boss']), oneDone).map((f) => foldWords(f, true))).toEqual(['Hide 1 finished helper']);
    // While a search is on, a helper at work the search didn't find is listed only for listing them
    // all, so the way back stays.
    expect(foldsOf(members, new Set(['boss']), atWork, true).map((f) => foldWords(f, true))).toEqual(['List only the helpers at work']);
  });

  it('says what leaves the list', () => {
    expect(foldWords({ kind: 'helpers', key: 'boss', title: 'The boss', hides: 0 }, true)).toBe('List only the helpers at work');
    // Snoozed ones are put away with the finished ones, and it says so.
    expect(foldWords({ kind: 'helpers', key: 'boss', title: 'The boss', hides: 2, snoozed: 2 }, true)).toBe('Hide 2 snoozed helpers');
    expect(foldWords({ kind: 'helpers', key: 'boss', title: 'The boss', hides: 3, snoozed: 1 }, true)).toBe('Hide 3 snoozed and finished helpers');
    expect(foldWords({ kind: 'sides', key: 'boss', title: 'The boss', hides: 1 }, true)).toBe('Hide 1 answered side conversation');
  });
});

describe('workingSince', () => {
  it('counts from what you last asked, a prompt sent while it works included', () => {
    expect(workingSince({ ...session('a', 'working', 5_000, 1_000), statusSince: 2_000 })).toBe(2_000);
    expect(workingSince({ ...session('a', 'working', 5_000, 4_000), statusSince: 2_000 })).toBe(4_000);
  });
  it('says nothing when its status does not say when it began', () => {
    expect(workingSince({ ...session('a', 'working', 5_000, 4_000), statusSince: null })).toBeNull();
  });
});

describe('waitingOnHelpers', () => {
  it('treats idle and stopped unsnoozed parents with active reporting helpers as working/waiting', () => {
    const base = { ...session('boss', 'idle', 5_000, 1_000), excerpt: 'Sent tasks.', waitingHelpers: { working: 2, waiting: 0, since: 3_000 } };
    expect(waitingOnHelpers(base)).toBe(true);
    expect(listedStatus(base)).toBe('working');
    expect(workingSince(base)).toBe(3_000);
    expect(sessionHeadline(base)[1]).toBe('Waiting on 2 helpers');

    const stopped = { ...base, status: 'stopped' as const };
    expect(waitingOnHelpers(stopped)).toBe(true);
    expect(listedStatus(stopped)).toBe('working');

    // Unread, working, or snoozed keep their own status and headline.
    const unread = { ...base, status: 'unread' as const };
    expect(waitingOnHelpers(unread)).toBe(false);
    expect(listedStatus(unread)).toBe('unread');
    expect(sessionHeadline(unread)[1]).toBe('Sent tasks.');

    const snoozed = { ...base, snoozedUntil: 99_000 };
    expect(waitingOnHelpers(snoozed)).toBe(false);
    expect(listedStatus(snoozed)).toBe('idle');
    expect(sessionHeadline(snoozed)[1]).toBe('Sent tasks.');
  });

  it('formats helper counts cleanly when some or all helpers need the user', () => {
    expect(waitingHelpersWords({ working: 1, waiting: 0 })).toBe('Waiting on 1 helper');
    expect(waitingHelpersWords({ working: 3, waiting: 0 })).toBe('Waiting on 3 helpers');
    expect(waitingHelpersWords({ working: 2, waiting: 1 })).toBe('Waiting on 3 helpers · 1 needs you');
    expect(waitingHelpersWords({ working: 1, waiting: 2 })).toBe('Waiting on 3 helpers · 2 need you');
    expect(waitingHelpersWords({ working: 0, waiting: 1 })).toBe('Waiting on 1 helper · needs you');
    expect(waitingHelpersWords({ working: 0, waiting: 2 })).toBe('Waiting on 2 helpers · 2 need you');
  });
});
