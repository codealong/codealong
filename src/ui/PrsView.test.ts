import { describe, expect, it } from 'vitest';
import * as fx from '../testing/fixtures';
import type { GitInfo, PrItem, Session } from '../types';
import { inPrTab, prAgentWork, prMove, prPlaces, prSections, prTabCounts, syncWords, type PrRowItem } from './PrsView';

const lane = (id: string) => fx.lane({ id });
const session = (key: string) => fx.session({ key });

describe('prPlaces', () => {
  it('lists the worktrees that hold the PR first, each with its sessions', () => {
    const [held, other] = [lane('held'), lane('other')];
    const places = prPlaces([held], [
      { lane: other, session: session('a') },
      { lane: held, session: session('b') },
      { lane: other, session: session('c') },
    ]);
    expect(places.map((p) => [p.lane.id, p.holds, p.sessions.map((s) => s.key)])).toEqual([
      ['held', true, ['b']],
      ['other', false, ['a', 'c']],
    ]);
  });

  it('keeps a worktree that holds the PR even with no sessions', () => {
    expect(prPlaces([lane('held')], []).map((p) => [p.lane.id, p.sessions.length])).toEqual([['held', 0]]);
  });
});

describe('syncWords', () => {
  const git = (g: Partial<GitInfo>): GitInfo => fx.git({ upstream: 'origin/x', ...g });

  it('says what GitHub is missing or has that the worktree lacks', () => {
    expect(syncWords(git({}))).toBe('pushed · clean');
    expect(syncWords(git({ ahead: 2, dirty: 1 }))).toBe('2 unpushed commits · 1 uncommitted file');
    expect(syncWords(git({ behind: 1 }))).toBe('1 commit behind');
  });

  it("doesn't claim a branch is pushed without an upstream", () => {
    expect(syncWords(git({ upstream: null }))).toBe('clean');
    expect(syncWords(git({ upstream: null, dirty: 3 }))).toBe('3 uncommitted files');
    expect(syncWords(null)).toBeNull();
  });
});

describe('prSections', () => {
  const row = (number: number, over: Partial<PrItem> = {}): PrRowItem => {
    const pr = fx.prItem({ number, ...over });
    return { kind: 'pr', key: pr.key, pr, lane: null, sessions: [], places: [], primary: null };
  };

  it('puts snoozed reviews apart, the soonest back first, until they wait on you again', () => {
    const rows = [
      row(1, { reviewRequested: true }),
      row(2, { reviewRequested: true, snoozedUntil: 300 }),
      row(3, { mine: true }),
      row(4),
      row(5, { reviewRequested: true, snoozedUntil: 100 }),
      row(6, { state: 'merged', mergedAt: 5 }),
    ];
    expect(prSections(rows).map((s) => [s.id, s.rows.map((r) => r.pr.number)])).toEqual([
      ['requested', [1]],
      ['mine', [3]],
      ['others', [4]],
      ['snoozed', [5, 2]],
      ['done', [6]],
    ]);
  });

  it('puts what needs you first, by what it needs: a review, a merge, then work', () => {
    const held = { stage: 'reviewing', head: 'abc', at: 1, rounds: 1, holds: true } as const;
    const rows = [
      row(1, { mine: true }),
      row(2, { mine: true, merge: 'clean', checks: fx.checks({ passed: 2 }) }),
      row(3, { reviewRequested: true, autoReview: held }),
      row(4, { mine: true, checks: fx.checks({ failed: 1 }) }),
      row(5, { reviewRequested: true }),
      row(6, { mine: true, state: 'changes' }),
      row(7, { mine: true, state: 'changes', turn: { kind: 'rereviewAsked', who: 'ken' } }),
      row(8, { merge: 'clean' }),
      row(9, { mine: true, state: 'approved', merge: 'clean', checks: fx.checks({ passed: 2 }), staleApproval: { by: ['ana'], commit: 'a11ce55' } }),
    ];
    expect(prSections(rows).map((s) => [s.id, s.label, s.rows.map((r) => r.pr.number)])).toEqual([
      ['requested', 'Review requested', [5]],
      ['ready', 'Ready to merge', [2]],
      ['work', 'Needs work', [4, 6]],
      ['agent', 'Agent reviewing', [3]],
      ['mine', 'Yours', [1, 7, 9]],
      ['others', 'Others', [8]],
    ]);
  });

  describe('in tabs', () => {
    const held = { stage: 'reviewing', head: 'abc', at: 1, rounds: 1, holds: true } as const;
    const rows = [
      row(1, { mine: true }),
      row(2, { mine: true, merge: 'clean', checks: fx.checks({ passed: 2 }) }),
      row(3, { reviewRequested: true, autoReview: held }),
      row(4, { mine: true, state: 'draft' }),
      row(5, { reviewRequested: true }),
      row(6, { reviewRequested: true, snoozedUntil: 100 }),
      row(7),
      row(8, { mine: true, state: 'merged', mergedAt: 5 }),
      row(9, { state: 'closed', closedAt: 4 }),
    ];
    const shown = (tab: 'all' | 'mine' | 'others') => prSections(rows, 'status', tab).map((s) => [s.label, s.rows.map((r) => r.pr.number)]);

    it('All lists everyone’s, what needs you first', () => {
      expect(shown('all')).toEqual([
        ['Review requested', [5]],
        ['Ready to merge', [2]],
        ['Agent reviewing', [3]],
        ['Yours', [1, 4]],
        ['Others', [7]],
        ['Snoozed', [6]],
        ['Merged & closed', [8, 9]],
      ]);
    });

    it('Yours lists yours: ready to merge, then waiting on others, then drafts', () => {
      expect(shown('mine')).toEqual([
        ['Ready to merge', [2]],
        ['Waiting on others', [1]],
        ['Drafts', [4]],
        ['Merged & closed', [8]],
      ]);
    });

    it('puts a merge of yours you snoozed under Snoozed, needing nothing of you till then', () => {
      const snoozed = row(2, { mine: true, merge: 'clean', checks: fx.checks({ passed: 2 }), waitsToMerge: true, snoozedUntil: 100 });
      const listed = rows.map((r) => (r.pr.number === 2 ? snoozed : r));
      expect(prSections(listed, 'status', 'mine').map((s) => [s.label, s.rows.map((r) => r.pr.number)])).toEqual([
        ['Waiting on others', [1]],
        ['Drafts', [4]],
        ['Snoozed', [2]],
        ['Merged & closed', [8]],
      ]);
      expect(prMove(snoozed)).toBeNull();
    });

    it('Others lists everyone else’s: reviews asked of you, the agent’s, snoozed, then the rest', () => {
      expect(shown('others')).toEqual([
        ['Review requested', [5]],
        ['Agent reviewing', [3]],
        ['Snoozed', [6]],
        ['Not asking you', [7]],
        ['Merged & closed', [9]],
      ]);
    });

    it('sorted by when opened, lists only the tab’s', () => {
      expect(prSections(rows, 'opened', 'mine').flatMap((s) => s.rows.map((r) => r.pr.number)).sort()).toEqual([1, 2, 4, 8]);
    });

    it('counts what needs you in each', () => {
      expect(prTabCounts(rows)).toEqual({ all: 2, mine: 1, others: 1 });
      expect([inPrTab({ mine: true }, 'mine'), inPrTab({ mine: true }, 'others'), inPrTab({ mine: false }, 'all')]).toEqual([true, false, true]);
    });
  });

  // Sort orders the rows and Group heads them (asked 2026-12-21): by when opened, under the status
  // headings, no day's, and with no groups all of them under none.
  it('by when opened, lists each heading’s the newest first, and with no groups every open one, snoozed ones too', () => {
    const now = new Date(2026, 9, 14, 12).getTime();
    const day = (n: number) => new Date(2026, 9, 14 - n, 9).getTime();
    const rows = [
      row(1, { createdAt: day(3), reviewRequested: true }),
      row(2, { createdAt: day(0) }),
      row(3, { createdAt: day(1), reviewRequested: true, snoozedUntil: now + 1 }),
      row(4, { createdAt: day(30) }),
      row(5, { createdAt: day(0) + 1000, mine: true }),
      row(6, { createdAt: day(0), state: 'merged', mergedAt: 5 }),
    ];
    const ids = (flat: boolean) => prSections(rows, 'opened', 'all', flat).map((s) => [s.id, s.rows.map((r) => r.pr.number)]);
    expect(ids(false)).toEqual([
      ['requested', [1]],
      ['mine', [5]],
      ['others', [2, 4]],
      ['snoozed', [3]],
      ['done', [6]],
    ]);
    expect(ids(true)).toEqual([
      ['all', [5, 2, 3, 1, 4]],
      ['done', [6]],
    ]);
    // By status with no groups, in the headings' order.
    expect(prSections(rows, 'status', 'all', true).map((s) => [s.id, s.rows.map((r) => r.pr.number)])).toEqual([
      ['all', [1, 5, 2, 4, 3]],
      ['done', [6]],
    ]);
  });
});

describe('Fixing and Working', () => {
  const row = (number: number, over: Partial<PrItem> = {}, statuses: Session['status'][] = []): PrRowItem => {
    const pr = fx.prItem({ number, ...over });
    const sessions = statuses.map((status, i) => ({ lane: lane('w'), session: fx.session({ key: `s${number}-${i}`, status }) }));
    return { kind: 'pr', key: pr.key, pr, lane: null, sessions, places: [], primary: null };
  };

  const one = (over: Partial<Session>, pr: Partial<PrItem> = {}) => ({ ...row(9, pr), sessions: [{ lane: lane('w'), session: fx.session(over) }] });

  it('is Working on a draft and Fixing once it’s out for review, while a session works on it', () => {
    expect(prAgentWork(row(1, { state: 'draft' }, ['idle', 'working']))).toBe('working');
    expect(prAgentWork(row(2, { state: 'open' }, ['working']))).toBe('fixing');
    expect(prAgentWork(row(3, { state: 'changes' }, ['working']))).toBe('fixing');
    expect(prAgentWork(row(4, { state: 'approved' }, ['working']))).toBe('fixing');
    expect(prAgentWork(row(5, { state: 'open' }, ['unread', 'needs', 'stopped']))).toBeNull();
    expect(prAgentWork(row(6, { state: 'merged' }, ['working']))).toBeNull();
    // One set aside for its side conversation is at work too, as the Working filter says.
    expect(prAgentWork(one({ status: 'needs', aside: 1 }))).toBe('fixing');
  });

  it('leaves out a session that only made or visited its worktree, an archived one, and Codealong’s own review', () => {
    expect(prAgentWork(one({ status: 'working', visitor: 'made this worktree' }))).toBeNull();
    expect(prAgentWork(one({ status: 'working', archived: true }))).toBeNull();
    expect(prAgentWork(row(7, { headOid: 'abc', autoReview: { stage: 'reviewing', head: 'abc', at: 1, rounds: 1, holds: false } }))).toBeNull();
    // The review's own session, listed on the PR as having worked on it, isn't an agent at work.
    const reviewing = { headOid: 'abc', autoReview: { stage: 'reviewing' as const, head: 'abc', at: 1, rounds: 1, holds: true } };
    const reviewer = { status: 'working' as const, helper: { pr: 'o/r#9' } };
    expect(prAgentWork(one(reviewer, { mine: true, ...reviewing }))).toBeNull();
    // Once you talk to it, it works for you: asked to fix the PR, it's at work on it.
    expect(prAgentWork(one({ ...reviewer, helper: { pr: 'o/r#9', yours: true } }, { mine: true }))).toBe('fixing');
    // A review held for the agent stays under Agent reviewing, whatever else works on it.
    const held = one(reviewer, { reviewRequested: true, ...reviewing });
    held.sessions.push({ lane: lane('w'), session: fx.session({ key: 'other', status: 'working' }) });
    expect(prAgentWork(held)).toBe('fixing');
    expect(prSections([held], 'status', 'all').map((s) => s.id)).toEqual(['agent']);
  });

  it('includes a primary that took the PR over while it is working, matching merge_waits', () => {
    const lead = { key: 'lead', status: 'working' as const };
    expect(prAgentWork(one(lead, { primary: 'lead', takenOver: true }))).toBe('fixing');
    expect(prAgentWork(one(lead, { primary: 'lead' }))).toBe('fixing');
  });

  it('ignores a busy parent listed only viaHelper while its helper is still primary', () => {
    const helper = fx.session({ key: 'helper', status: 'idle' });
    const bot = fx.session({ key: 'bot', status: 'working' });
    const r: PrRowItem = {
      kind: 'pr',
      key: 'pr:o/r#11',
      pr: fx.prItem({
        number: 11,
        state: 'open',
        primary: 'helper',
        takenOver: false,
        sessions: [
          { key: 'helper', lane: '/w' },
          { key: 'bot', lane: '/main', viaHelper: true },
        ],
      }),
      lane: lane('/w'),
      sessions: [
        { lane: lane('/w'), session: helper },
        { lane: lane('/main'), session: bot, viaHelper: true },
      ],
      places: [],
      primary: null,
    };
    expect(prAgentWork(r)).toBeNull();
    // Once the helper is archived and the parent took over as primary, it counts as working.
    const taken: PrRowItem = {
      ...r,
      pr: { ...r.pr, primary: 'bot', takenOver: true },
      sessions: [
        { lane: lane('/w'), session: { ...helper, archived: true } },
        { lane: lane('/main'), session: bot, viaHelper: true },
      ],
    };
    expect(prAgentWork(taken)).toBe('fixing');
  });

  it('isn’t your move while an agent is at work on it, unless your review is asked for', () => {
    const failing = { mine: true, checks: { passed: 1, failed: 1, pending: 0, skipped: 0, failing: [] } };
    expect(prMove(row(1, failing))).toBe('alert');
    expect(prMove(row(2, failing, ['working']))).toBeNull();
    expect(prMove(row(3, { reviewRequested: true }, ['working']))).toBe('attn');
    // The tabs count what's your move.
    expect(prTabCounts([row(1, failing), row(2, failing, ['working']), row(3, { reviewRequested: true }, ['working'])])).toEqual({ all: 2, mine: 1, others: 1 });
  });

  it('are sections of their own, out of what a merge or work of yours would put them under, never a review asked of you', () => {
    const ready = { mine: true, state: 'approved' as const, merge: 'clean' as const, checks: { passed: 3, failed: 0, pending: 0, skipped: 0, failing: [] } };
    const failing = { mine: true, checks: { passed: 1, failed: 1, pending: 0, skipped: 0, failing: [] } };
    const rows = [
      row(1, { mine: true }),
      row(2, failing, ['working']),
      row(3, { mine: true, state: 'draft' }, ['working']),
      row(4, { mine: true, state: 'draft' }),
      row(5, ready, ['working']),
      row(6, { reviewRequested: true }, ['working']),
      row(7, failing),
      row(8, { mine: true, state: 'merged', mergedAt: 5 }, ['working']),
    ];
    const ids = (tab: 'all' | 'mine' | 'others') => prSections(rows, 'status', tab).map((s) => [s.id, s.rows.map((r) => r.pr.number)]);
    expect(ids('all')).toEqual([
      ['requested', [6]],
      ['work', [7]],
      ['fixing', [2, 5]],
      ['working', [3]],
      ['mine', [1, 4]],
      ['done', [8]],
    ]);
    expect(ids('mine')).toEqual([
      ['work', [7]],
      ['fixing', [2, 5]],
      ['working', [3]],
      ['waiting', [1]],
      ['drafts', [4]],
      ['done', [8]],
    ]);
    // Sorted by when opened, the same headings.
    expect(prSections(rows, 'opened', 'all').map((s) => s.id)).toEqual(ids('all').map(([id]) => id));
  });
});
