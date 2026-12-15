// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { act, engine, mountHook, settle } from './testing/dom';
import { combinedAnalytics, combinedCost, computers, requests } from './deviceReports';
import { byProject } from './spend';
import * as fx from './testing/fixtures';
import type { Analytics, DeviceReport, Spent, TokenReport } from './types';
import { useUsageReports } from './ui/useUsageReports';

const sign = { email: 'sam@example.com', organization: 'northwind' };
const here = [fx.usage({ account: 'work', signedInAs: sign })];
const there = fx.deviceView({ short: 'abc', online: true, name: 'Studio', usage: [
  fx.usage({ account: 'atlas', signedInAs: sign }),
  fx.usage({ account: 'work', signedInAs: { ...sign, organization: 'kestrel' } }),
] });
const view = fx.devicesView({ devices: [there], phones: [fx.deviceView({ kind: 'phone' })] });
const [local, remote] = computers(here, view.devices, new Map());

function spent(key: string): Spent {
  return { key, api: 15, paid: 2, calls: 3, tokens: { input: 20, cacheRead: 11, cacheWrite: 4, output: 5, reasoning: 2 }, unpriced: 8, lastAt: 1 };
}

const day = '2026-11-02';
function cost(a: string, extraToday = true): TokenReport {
  return {
    days: ['2026-11-01', day].map((date) => {
      const extra = (date === day) === extraToday ? 4 : 0;
      return { day: date, paid: 11 + extra, tokens: 20, api: { [a]: 7.5 }, plans: { [a]: 10 }, extra: { [a]: extra } };
    }),
    paid: 26, total: spent(''), paying: [{ account: a, plan: 20, monthly: 300, perToken: false, tokens: 2, extra: 4, extraNow: [4, 100] }],
    accounts: [{ ...spent(a), paid: 26 }], sessions: [{ ...spent('s'), account: a }], models: [spent('northwind')],
    folders: [spent('/app')], hands: [spent('you')], origins: [spent('fork')], subagents: spent('subagents'),
    unpriced: ['unknown'], untracked: [], asOf: 50, filling: false,
  };
}

function activity(account: string): Analytics {
  const counts = [{ key: 'you', n: 2 }];
  const row = { key: account, counts: { you: 2 }, stances: { asks: 2 }, lastAt: 10 };
  return {
    on: true, asOf: 40, filling: false,
    part: {
      days: [{ day, sources: row.counts, stances: row.stances }], hands: counts, sources: counts, stances: [{ key: 'asks', n: 2 }],
      marks: { mid: 1, afterStop: 0, pickedFirst: 0, pickedOffered: 0, ownWords: 0, allowed: 5, denied: 1, suggested: 0, chars: 120 },
      accounts: [row], folders: [{ ...row, key: '/app' }], sessions: [{ ...row, key: 's', account }], prompts: [], unread: 1, reading: false,
    },
    outcomes: {
      began: counts, left: 1, finished: 0, lookedFinished: 0, unfinished: 1, unknown: 0, reopened: 0, byAgents: 1, standings: [{ key: 'asks', n: 1 }],
      list: [{ session: 's', account, title: '', folder: '/app', at: 10, standing: 'asks', said: '', unread: false, reopened: false, what: 'done' }], hanging: [],
    },
  };
}

describe('one Analytics window across personal computers', () => {
  it('maps aliases of a sign-in but keeps another organization with the same name separate', () => {
    expect(requests([local, remote], '', 'work').map((q) => q.account)).toEqual(['work', 'atlas']);
    expect(requests([local, remote], '', 'work · Studio')).toEqual([{ id: 'abc', online: true, account: 'work' }]);
    expect(requests([local, remote], 'here', null)).toHaveLength(1);
    expect(computers(here, null, new Map())).toEqual([local]);
    expect(computers(here, view.devices, new Map([['abc', ['retired']]]))[1].names.get('retired')).toBe('retired');
  });

  it('uses every alias for name matches, leaving ambiguous and historical names separate', () => {
    const third = fx.deviceView({ short: 'xyz', name: 'Laptop', usage: [fx.usage({ account: 'atlas' }), fx.usage({ account: 'work' })] });
    const machines = computers(here, [there, third], new Map());
    expect(machines[2].names.get('atlas')).toBe('work');
    const ambiguous = computers(here, [there, { ...third, usage: third.usage.slice(1) }], new Map());
    expect(ambiguous[2].names.get('work')).toBe('work · Laptop');
    const historical = computers([], [there], new Map([['here', ['work']]]));
    expect(historical[0].names.get('work')).toBe('work · This computer');
    expect(historical[1].names.get('work')).toBe('work');
  });

  it('keeps calls with no detailed analytics in the totals by session and turn origin', () => {
    const b = { ...cost('atlas'), hands: [], origins: [], subagents: null };
    const r = combinedCost([{ computer: local, cost: cost('work'), analytics: null }, { computer: remote, cost: b, analytics: null }])!;
    for (const list of [r.hands, r.origins]) {
      expect(list?.find((s) => s.key === '')?.api).toBe(15);
      expect(list?.reduce((n, s) => n + s.api, 0)).toBe(r.total.api);
    }
  });

  it('adds all calls but only one plan and one set of extra readings, even on different days', () => {
    const a = cost('work');
    const b = cost('atlas', false);
    const r = combinedCost([{ computer: local, cost: a, analytics: null }, { computer: remote, cost: b, analytics: null }])!;
    expect(r.paid).toBe(28);
    expect(r.days.map((d) => d.paid)).toEqual([12, 16]);
    expect(r.days[0].api).toEqual({ work: 15 });
    expect(r.paying).toEqual([{ ...a.paying[0], tokens: 4 }]);
    expect(r.accounts).toMatchObject([{ key: 'work', paid: 28, api: 30, calls: 6 }]);
    expect(r.total.tokens).toEqual({ input: 40, cacheRead: 22, cacheWrite: 8, output: 10, reasoning: 4 });
    for (const v of [r.hands, r.origins, r.models]) expect(v).toMatchObject([{ calls: 6, unpriced: 16 }]);
    expect(r.subagents?.api).toBe(30);
    expect(r.sessions.map((s) => s.key)).toEqual(['s', '@abc:s']);
    const lanes = [fx.lane({ path: '/app', project: 'Atlas' }), fx.lane({ path: '/app', project: 'Kestrel', device: { short: 'abc', name: 'Studio', color: 'blue', online: true, lastSeen: null } })];
    expect(byProject(r.folders, lanes).map((p) => p.key).sort()).toEqual(['Atlas', 'Kestrel']);
    expect(a).toEqual(cost('work'));
  });

  it('combines daily counts, marks, sessions and outcomes on the computers that have Analytics on', () => {
    const data = [{ computer: local, cost: cost('work'), analytics: activity('work') }, { computer: remote, cost: cost('atlas'), analytics: activity('atlas') }];
    const { part, outcomes } = combinedAnalytics(data)!;
    expect(part.days).toEqual([{ day, sources: { you: 4 }, stances: { asks: 4 } }]);
    expect(part.marks).toMatchObject({ allowed: 10, chars: 240 });
    expect(part.accounts).toMatchObject([{ key: 'work', counts: { you: 4 } }]);
    expect(part.sessions.map((s) => s.key)).toEqual(['s', '@abc:s']);
    expect(outcomes).toMatchObject({ left: 2, byAgents: 2, began: [{ key: 'you', n: 4 }] });
    expect(outcomes.list.map((r) => r.session)).toEqual(['s', '@abc:s']);
    data[1].analytics.on = false;
    expect(combinedAnalytics(data)?.outcomes.left).toBe(1);
  });

  it('keeps good reports when another computer needs an update or has Analytics off', async () => {
    engine.answer('token_report', () => cost('work'));
    engine.answer('analytics_report', () => activity('work'));
    engine.answer('device_report', () => { throw new Error('Update Codealong'); });
    const h = mountHook((days) => useUsageReports(here, view, '', 'work', days, true), 7);
    await settle();
    expect(h.current.report?.total.api).toBe(15);
    expect(h.current.missing[0]).toMatch(/Studio.*Update Codealong/);
    expect(engine.sent('device_report')[0]).toMatchObject({ account: 'atlas', days: 7 });
    engine.answer('device_report', () => ({ cost: cost('atlas'), analytics: { on: false } }));
    h.rerender(30);
    await settle();
    expect(h.current.missing).toEqual([]);
    expect(h.current.off).toEqual(['Studio']);
    expect(h.current.report?.total.api).toBe(30);
    expect(h.current.analytics?.outcomes.left).toBe(1);
  });

  it('only refreshes the computer that reconnects, keeping local results without another read', async () => {
    engine.answer('token_report', () => cost('work'));
    engine.answer('device_report', () => ({ cost: cost('atlas'), analytics: null }));
    const h = mountHook((devices) => useUsageReports(here, devices, '', null, 7, false), view);
    await settle();
    expect(h.current.report?.total.api).toBe(30);
    h.rerender({ ...view, devices: [{ ...there, online: false }] });
    expect(h.current.report?.total.api).toBe(15);
    expect(h.current.missing).toEqual(['Studio is offline.']);
    expect(engine.sent('token_report')).toHaveLength(1);
    h.rerender({ ...view, devices: [{ ...there, linkedBack: false }] });
    expect(h.current.missing).toEqual(['Studio no longer has this computer linked.']);
    expect(engine.sent('device_report')).toHaveLength(1);
    h.rerender(view);
    expect(h.current.report?.total.api).toBe(15);
    await settle();
    expect(h.current.report?.total.api).toBe(30);
    expect(engine.sent('token_report')).toHaveLength(1);
    expect(engine.sent('device_report')).toHaveLength(2);
  });

  it.each([false, true])('holds the previous numbers while switching days, with a sleeping computer: %s', async (sleeping) => {
    const devices = sleeping ? { ...view, devices: [{ ...there, online: false }] } : null;
    engine.answer('token_report', () => cost('work'));
    const h = mountHook((days) => useUsageReports(here, devices, '', null, days, false), 7);
    await settle();
    engine.answer('token_report', () => ({ ...cost('work'), total: { ...spent(''), api: 100 } }));
    h.rerender(30);
    expect(h.current.waiting).toEqual(['This computer']);
    expect(h.current.report?.total.api).toBe(15);
    await settle();
    expect(h.current.report?.total.api).toBe(100);
    expect(h.current.waiting).toEqual([]);
  });

  it('shows completed results immediately, ignores late responses and only asks again for changed filters', async () => {
    let finish!: (r: DeviceReport) => void;
    engine.answer('device_report', () => new Promise<DeviceReport>((resolve) => { finish = resolve; }));
    engine.answer('token_report', () => cost('work'));
    const h = mountHook(({ picked, devices }) => useUsageReports(here, devices, picked, null, 7, false), { picked: '', devices: view });
    await settle();
    expect(h.current.waiting).toEqual(['Studio']);
    expect(h.current.report?.total.api).toBe(15);
    h.rerender({ picked: '', devices: { ...view, lanes: [fx.lane()] } });
    expect(engine.sent('device_report')).toHaveLength(1);
    h.rerender({ picked: 'here', devices: view });
    await act(async () => finish({ cost: cost('atlas'), analytics: null }));
    expect(h.current.report?.total.api).toBe(15);
    expect(h.current.waiting).toEqual([]);
    h.rerender({ picked: '', devices: { ...view, devices: [{ ...there, online: false }] } });
    await settle();
    expect(h.current.missing).toEqual(['Studio is offline.']);
    expect(engine.sent('device_report')).toHaveLength(1);
  });
});
