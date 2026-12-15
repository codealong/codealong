// Each linked computer answers from its own ledger. Combine only the reports the window asked
// for, never the lanes a computer saw on another one. A subscription has one plan and one set
// of extra-usage readings, but each computer has its own calls, sessions and folders.

import { partByProject, sum, yours } from './analytics';
import { matchOf, type AccountKey } from './deviceAccounts';
import { deviceLabel } from './devices';
import { addSpent, totalTokens } from './spend';
import type { AccountPaid, Analytics, Count, DeviceReport, DeviceView, PartDay, PartRow, SpendDay, Spent, TokenReport } from './types';

export interface Computer {
  id: string;
  name: string;
  online: boolean;
  unlinked: boolean;
  // Its name for the account -> the window's name for the same subscription.
  names: Map<string, string>;
}

export interface Source extends DeviceReport {
  computer: Computer;
}

/** Prefer actual sign-ins, then unambiguous name matches, as Settings does. Never let one
 *  computer's two accounts collapse into a single filter. */
export function computers(here: AccountKey[], linked: DeviceView[] | null, known: Map<string, string[]>): Computer[] {
  const machines = [{ id: 'here', name: 'This computer', online: true, unlinked: false, usage: here },
    ...(linked ?? []).map((d) => ({ id: d.short, name: deviceLabel(d.name), online: d.online && d.linkedBack, unlinked: d.online && !d.linkedBack, usage: d.usage }))];
  const rows = machines.flatMap((m) => m.usage.map((u) => ({ m, u })));
  const groups: { identity: AccountKey; members: typeof rows; label?: string }[] = [];
  // Resolve specific organizations before any sign-in missing its organization, then names.
  const detail = (u: AccountKey) => !u.signedInAs?.email ? 0 : u.signedInAs.organization ? 2 : 1;
  for (const row of [...rows].sort((a, b) => detail(b.u) - detail(a.u))) {
    const matches = groups.filter((g) => {
      if (g.members.some((r) => r.m === row.m)) return false;
      // A third computer without sign-in details may know any of the subscription's aliases.
      return detail(row.u) ? matchOf(g.identity, row.u) : g.members.some((r) => matchOf(r.u, row.u));
    });
    const best = matches.length === 1 ? matches[0] : matches.find((g) => !detail(g.identity));
    if (best) best.members.push(row);
    else groups.push({ identity: row.u, members: [row] });
  }
  const groupOf = new Map(groups.flatMap((g) => g.members.map((r) => [r, g] as const)));
  const taken = new Set<string>();
  const unique = (account: string, machine: typeof machines[number]) => {
    let label = account;
    if (taken.has(label)) label = account + ' · ' + machine.name;
    if (taken.has(label)) label += ' (' + machine.id + ')';
    taken.add(label);
    return label;
  };
  const result = new Map(machines.map((m) => [m, new Map<string, string>()]));
  for (const row of rows) {
    const group = groupOf.get(row)!;
    group.label ??= unique(row.u.account, row.m);
    result.get(row.m)!.set(row.u.account, group.label);
  }
  // Allocate historical accounts last. A slow ledger mustn't take a live account's label.
  return machines.map((m) => {
    const names = result.get(m)!;
    for (const account of known.get(m.id) ?? []) if (!names.has(account)) names.set(account, unique(account, m));
    return { id: m.id, name: m.name, online: m.online, unlinked: m.unlinked, names };
  });
}

export function requests(machines: Computer[], picked: string, label: string | null) {
  return machines.flatMap((m) => {
    if (picked && m.id !== picked) return [];
    const name = [...m.names].find(([, a]) => a === label)?.[0];
    if (label && !name) return [];
    return [{ id: m.id, online: m.online, account: name ?? null }];
  });
}

function key(m: Computer, value: string): string {
  return m.id === 'here' ? value : `@${m.id}:${value}`;
}

function account(m: Computer, name: string) {
  return m.names.get(name) ?? name;
}

function rows(sources: Source[], by: 'accounts' | 'models' | 'origins' | 'hands' | 'folders'): Spent[] {
  const out = new Map<string, Spent>();
  for (const { cost, computer: m } of sources) {
    // With detailed Analytics off the computer still contributes all its calls, under
    // “Not known” when grouping them by how a session or turn began.
    const list = cost[by] ?? [];
    const unknown = (by === 'origins' || by === 'hands') && !list.length && cost.total.calls;
    for (const s of unknown ? [{ ...cost.total, key: '' }] : list) {
      const label = by === 'accounts' ? account(m, s.key) : by === 'folders' ? key(m, s.key) : s.key;
      const had = out.get(label);
      if (had) addSpent(had, s);
      else out.set(label, { ...s, key: label, tokens: { ...s.tokens } });
    }
  }
  return [...out.values()].sort((a, b) => b.api - a.api || totalTokens(b.tokens) - totalTokens(a.tokens));
}

function total(items: Spent[]): Spent {
  const out = { ...items[0], tokens: { ...items[0].tokens } };
  for (const item of items.slice(1)) addSpent(out, item);
  return out;
}

/** Prefer the first configured plan (this computer first) and one history of the provider's
 *  cumulative charges. A second computer's readings needn't fall on the same day. */
function subscriptions(sources: Source[], accounts: Spent[]) {
  const paying = new Map<string, AccountPaid>();
  const plans = new Map<string, Computer>();
  const extras = new Map<string, Computer>();
  for (const { computer: m, cost } of sources) {
    for (const p of cost.paying) {
      const label = account(m, p.account);
      const row = paying.get(label) ?? { ...p, account: label, tokens: 0 };
      row.tokens += p.tokens;
      row.perToken ||= p.perToken;
      if (p.plan && !plans.has(label)) {
        plans.set(label, m);
        row.plan = p.plan;
        row.monthly = p.monthly;
      }
      if (p.extraNow && (!extras.has(label) || (!row.extra && p.extra))) {
        extras.set(label, m);
        row.extra = p.extra;
        row.extraNow = p.extraNow;
      }
      paying.set(label, row);
    }
  }
  const days = new Map<string, SpendDay>();
  const deducted = new Map<string, number>();
  for (const { computer: m, cost } of sources) {
    for (const d of cost.days) {
      const day = days.get(d.day) ?? { day: d.day, tokens: 0, paid: 0, api: Object.create(null) };
      day.tokens += d.tokens;
      day.paid += d.paid;
      for (const [a, api] of Object.entries(d.api)) {
        const label = account(m, a);
        day.api[label] = (day.api[label] ?? 0) + api;
      }
      for (const [kind, chosen] of [['plans', plans], ['extra', extras]] as const) {
        for (const [a, amount] of Object.entries(d[kind] ?? {})) {
          const label = account(m, a);
          if (chosen.get(label) === m) continue;
          day.paid -= amount;
          deducted.set(label, (deducted.get(label) ?? 0) + amount);
        }
      }
      days.set(d.day, day);
    }
  }
  for (const row of accounts) row.paid -= deducted.get(row.key) ?? 0;
  return { paying: [...paying.values()], days: [...days.values()].sort((a, b) => a.day.localeCompare(b.day)) };
}

function freshness(items: { asOf: number; filling: boolean }[]) {
  return { asOf: Math.min(...items.map((r) => r.asOf)), filling: items.some((r) => r.filling) };
}

export function combinedCost(sources: Source[]): TokenReport | null {
  if (!sources.length) return null;
  if (sources.length === 1 && sources[0].computer.id === 'here') return sources[0].cost;
  const accounts = rows(sources, 'accounts');
  const { paying, days } = subscriptions(sources, accounts);
  const subagents = sources.flatMap(({ cost }) => cost.subagents ?? []);
  const sessions = sources.flatMap(({ cost, computer: m }) => cost.sessions.map((s) => ({
    ...s, key: key(m, s.key), account: s.account && account(m, s.account),
  })));
  const problems = sources.flatMap(({ cost, computer: m }) => cost.problem ? [`${m.name} — ${cost.problem}`] : []);
  return {
    accounts, days, paying, paid: sum(days.map((d) => d.paid)),
    total: total(sources.map((s) => s.cost.total)),
    models: rows(sources, 'models'), folders: rows(sources, 'folders'),
    hands: rows(sources, 'hands'), origins: rows(sources, 'origins'),
    subagents: subagents.length ? total(subagents) : null,
    sessions: sessions.sort((a, b) => b.api - a.api || b.lastAt - a.lastAt).slice(0, 200),
    unpriced: [...new Set(sources.flatMap(({ cost }) => cost.unpriced))],
    untracked: [...new Set(sources.flatMap(({ cost, computer: m }) => cost.untracked.map((a) => account(m, a))))],
    problem: problems.join('. ') || null,
    ...freshness(sources.map((s) => s.cost)),
  };
}

function counts(items: Count[]): Count[] {
  const out = new Map<string, number>();
  for (const { key, n } of items) out.set(key, (out.get(key) ?? 0) + n);
  return [...out].map(([key, n]) => ({ key, n })).sort((a, b) => b.n - a.n || a.key.localeCompare(b.key));
}

function byDay(items: PartDay[]) {
  const days = new Map<string, PartDay>();
  for (const day of items) {
    const row: PartDay = days.get(day.day) ?? { day: day.day, sources: {}, stances: {} };
    for (const by of ['sources', 'stances'] as const) {
      for (const [k, n] of Object.entries(day[by])) row[by][k] = (row[by][k] ?? 0) + n;
    }
    days.set(day.day, row);
  }
  return [...days.values()].sort((a, b) => a.day.localeCompare(b.day));
}

function earliest(items: (number | undefined | null)[]) {
  const times = items.filter((n): n is number => n != null);
  return times.length ? Math.min(...times) : null;
}

export function combinedAnalytics(sources: Source[]): Analytics | null {
  const reports = sources.flatMap(({ computer, analytics: a }) => a?.on ? [{ computer, ...a }] : []);
  if (!reports.length) return null;
  if (reports.length === 1 && reports[0].computer.id === 'here') return reports[0];
  const parts = reports.map((r) => r.part);
  const outcomes = reports.map((r) => r.outcomes);
  const local = reports.find((r) => r.computer.id === 'here')?.part;
  const marks = { ...parts[0].marks };
  for (const k of Object.keys(marks) as (keyof typeof marks)[]) marks[k] = sum(parts.map((p) => p.marks[k]));
  const accounts: PartRow[] = [];
  const folders: PartRow[] = [];
  const sessions: PartRow[] = [];
  for (const { computer: m, part } of reports) {
    for (const r of part.accounts) accounts.push({ ...r, key: account(m, r.key) });
    for (const r of part.folders) folders.push({ ...r, key: key(m, r.key) });
    for (const r of part.sessions) sessions.push({ ...r, key: key(m, r.key), account: r.account && account(m, r.account) });
  }
  const number = (k: 'left' | 'finished' | 'lookedFinished' | 'unfinished' | 'unknown' | 'reopened' | 'byAgents') => sum(outcomes.map((o) => o[k]));
  const onMachine = <T extends { session: string; account: string }>(m: Computer, row: T) => ({
    ...row, session: key(m, row.session), account: account(m, row.account),
  });
  return {
    on: true, ...freshness(reports),
    part: {
      marks, days: byDay(parts.flatMap((p) => p.days)),
      sources: counts(parts.flatMap((p) => p.sources)), hands: counts(parts.flatMap((p) => p.hands)),
      stances: counts(parts.flatMap((p) => p.stances)),
      accounts: partByProject(accounts, (name) => name), folders,
      sessions: sessions.sort((a, b) => yours(b) - yours(a) || b.lastAt - a.lastAt).slice(0, 200),
      since: earliest(parts.map((p) => p.since)),
      // Prompt excerpts and the queue for the local prompt reader stay on their computer.
      prompts: local?.prompts ?? [], unread: local?.unread ?? 0, reading: !!local?.reading,
    },
    outcomes: {
      began: counts(outcomes.flatMap((o) => o.began)), standings: counts(outcomes.flatMap((o) => o.standings)),
      left: number('left'), finished: number('finished'), lookedFinished: number('lookedFinished'),
      unfinished: number('unfinished'), unknown: number('unknown'), reopened: number('reopened'), byAgents: number('byAgents'),
      since: earliest(outcomes.map((o) => o.since)),
      list: reports.flatMap(({ computer, outcomes }) => outcomes.list.map((r) => onMachine(computer, r))).sort((a, b) => b.at - a.at).slice(0, 200),
      hanging: reports.flatMap(({ computer, outcomes }) => outcomes.hanging.map((r) => onMachine(computer, r))).sort((a, b) => b.lastActivity - a.lastActivity),
    },
  };
}
