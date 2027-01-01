// Which account Auto or a routing group starts a session on, by its usage, pace, and limits
// (start/auto.rs has the same rules for `codealong start`): usage caps and buffers, per-model
// limit matching, accounts refused by a usage limit, fallback models, and the group strategies.

import type { Harness, Lane, Meter, ProjectCfg, RoutingGroup, StartAccount, StartOptions, Usage } from '../types';

/** An account's name, a routing group's name, or `auto` for Auto. */
export type Choice = string;

export const AUTO: Choice = 'auto';
/** An account this close to any limit could stall a new session. */
const NEAR_LIMIT = 90;
/** The room below an account's cap that Auto leaves on the account whose week resets soonest,
 *  and a fallback group on each member in turn, rather than spend it first, for the sessions
 *  already running there; `[routing] buffer` sets another (start.rs `BUFFER`). */
export const BUFFER = 5;

export function isAuto(c: Choice | null): boolean {
  return c === AUTO;
}

export function isGroup(c: Choice | null, groups: RoutingGroup[] = []): RoutingGroup | undefined {
  return c ? groups.find((g) => g.name === c) : undefined;
}

/** The name of the routing group Auto starts from in `project`: the project's `default`, else
 *  `[routing] auto`'s; empty for Auto's own rule (config.rs `auto_group`). */
export function autoGroupIn(options: StartOptions | null | undefined, project?: string | null): string {
  return (project ? options?.projectDefaults?.[project] : undefined) || options?.autoGroup || '';
}

/** `projects` with those whose Auto starts from group `from` on `to` instead, or on
 *  `[routing] auto`'s once it's gone (null): what renaming or removing a group in Settings ›
 *  Routing does to them. */
export function withGroupRenamed(projects: ProjectCfg[], from: string, to: string | null): ProjectCfg[] {
  return projects.map((p) => {
    if (p.default?.trim() !== from) return p;
    const { default: _gone, ...rest } = p;
    return to ? { ...rest, default: to } : rest;
  });
}

export function capOf(usageCap?: number | null): number {
  return usageCap != null && usageCap >= 1 && usageCap <= 100 ? usageCap : NEAR_LIMIT;
}

/** Where an account's buffer starts: below it, a start there leaves the sessions running on it
 *  their room (start/auto.rs `buffer_line`). */
function bufferLine(usageCap?: number | null, buffer?: number | null): number {
  return Math.max(0, capOf(usageCap) - (buffer ?? BUFFER));
}

/** Families that have their own weekly limits on Claude plans, as the usage report names them. */
const FAMILIES = ['fable', 'opus', 'sonnet', 'haiku'];

/** The family a model or alias belongs to, which per-model limits are named after. */
export function modelFamily(model: string | null): string | null {
  if (!model) return null;
  const m = model.toLowerCase();
  return FAMILIES.find((f) => m.includes(f)) ?? null;
}

/** The families a limit is for: one, or several joined by ` & ` as Antigravity's `Claude & GPT`
 *  is, lowercased. */
function familiesOf(limitModel: string): string[] {
  return limitModel
    .split(' & ')
    .map((f) => f.trim().toLowerCase())
    .filter(Boolean);
}

/**
 * The limits a session on `model` spends: those for every model, and those for a family its name
 * has. A model whose name has none of Claude's families nor any the account's limits are for
 * (none given and no account default, or `best`) could be any of them, so every limit counts.
 * `opusplan` names Opus, and its Sonnet half has no limit of its own. start.rs's `spends` has the
 * same rule.
 */
export function metersFor(u: Usage, model: string | null): Meter[] {
  const m = model?.toLowerCase() ?? '';
  const named = (limitModel: string) => familiesOf(limitModel).some((f) => m.includes(f));
  if (!FAMILIES.some((f) => m.includes(f)) && !u.meters.some((x) => x.model !== null && named(x.model))) return u.meters;
  return u.meters.filter((x) => x.model === null || named(x.model));
}

function near(m: Meter, cap?: number | null): boolean {
  if (cap != null && cap >= 1 && cap <= 100) return m.percent >= cap;
  return m.severity === 'critical' || m.percent >= NEAR_LIMIT;
}

/** The limit a model counts against beyond the account's own, like Fable's week. */
export function modelMeter(u: Usage | undefined, model: string | null): Meter | null {
  const family = modelFamily(model);
  if (!u || !family) return null;
  return u.meters.find((m) => m.model?.toLowerCase() === family) ?? null;
}

/** What Auto falls back to, best first, when an account's own model is nearly used up. */
const FALLBACK = ['opus', 'sonnet'];

/**
 * The model Auto starts an account on: its default (settings.json's `model`), unless that model's
 * own limit is nearly used up, as Fable's week can be while the account has room; then the best
 * other model with room, with the default's context size. `model` is null for the default, and
 * `spent` is the limit that ruled the default out.
 */
export function autoModel(defaultModel: string | null, u: Usage | undefined, cap?: number | null): { model: string | null; spent: Meter | null } {
  const own = modelMeter(u, defaultModel);
  if (!own || !near(own, cap)) return { model: null, spent: null };
  const long = /\[1m\]$/i.test(defaultModel ?? '');
  const family = modelFamily(defaultModel);
  for (const f of FALLBACK) {
    if (f === family) continue;
    const m = modelMeter(u, f);
    if (!m || !near(m, cap)) return { model: long ? `${f}[1m]` : f, spent: own };
  }
  return { model: null, spent: own };
}

/** Auto's account, and why: its weekly limit resets soonest, so its room is the first to be
 *  lost (`reset`); it has the most room (`room`); or there are no numbers to go by (`first`). */
export interface AutoPick {
  account: string;
  reason: 'reset' | 'pace' | 'room' | 'first';
  /** The weekly reset, for `reset` or `pace`. */
  resetsAt: number | null;
  /** The explicit model a routing group member set, when Auto or a group picked one. */
  model?: string | null;
  /** The effort a routing group member set, when a group picked one. */
  effort?: string | null;
}

/** Whether an account's command line would take `model`: one it lists, and for Claude Code any,
 *  since `--model` takes a model's full name too. The adapters' `offers_model` has the same rule
 *  (Codex's also takes the models its picker hides), which `codealong start --model` goes by. */
export function offersModel(a: StartAccount, model: string): boolean {
  return a.harness === 'claude' || (a.models ?? []).some((m) => m.id === model);
}

export function startable(accounts: StartAccount[]): StartAccount[] {
  return accounts.filter((a) => a.places.length > 0);
}

const REFUSED_FOR = 31 * 24 * 3_600_000;

/** Lanes for the Mac a start targets: this Mac's when mixed with another's, or all of them when
 *  already scoped to a remote Mac (`Quick.tsx`). */
function targetLanes(lanes: Lane[]): Lane[] {
  return lanes.some((l) => !l.device) ? lanes.filter((l) => !l.device) : lanes;
}

function modelMatches(sessionModel: string, memberModel: string): boolean {
  const sm = sessionModel.toLowerCase();
  const mm = memberModel.toLowerCase();
  return (
    sm === mm ||
    sm.includes(mm) ||
    mm.includes(sm) ||
    (modelFamily(sessionModel) !== null && modelFamily(sessionModel) === modelFamily(memberModel) && sm.endsWith('[1m]') === mm.endsWith('[1m]'))
  );
}

/** The accounts a usage limit has stopped on the target Mac's sessions (start.rs `refused_accounts`). */
export function refusedAccounts(lanes: Lane[], now: number): Set<string> {
  const sessions = targetLanes(lanes).flatMap((l) => l.sessions);
  const refused = new Map<string, number>();
  for (const s of sessions) {
    const l = s.limit;
    if (!l || (l.resetsAt != null && l.resetsAt <= now) || now - l.at >= REFUSED_FOR) continue;
    refused.set(s.account, Math.max(refused.get(s.account) ?? l.at, l.at));
  }
  const out = new Set<string>();
  for (const [acct, at] of refused) {
    const through = sessions.some((s) => s.account === acct && !s.limit && s.status !== 'working' && s.lastActivity > at);
    if (!through) out.add(acct);
  }
  return out;
}

/** The accounts Auto prefers among those that can start sessions: those of the first account's
 *  harness, so Auto keeps to one agent until its accounts are out of room. start.rs's
 *  `preferred_names` has the same rule. */
export function preferredNames(accounts: StartAccount[]): string[] {
  const can = startable(accounts);
  return can.filter((a) => a.harness === can[0]?.harness).map((a) => a.name);
}

interface UsageCandidate {
  name: string;
  preferred: boolean;
  on: string | null;
  usageCap?: number | null;
  buffer?: number | null;
}

/** Whether `m` is a weekly limit whose upcoming reset Auto spends before it expires: `week` or
 *  a weekly `model:<name>` meter. Shorter per-model windows (Antigravity's `model:Gemini:5h`,
 *  Codex's `"5h window, …"`) and monthly billing limits (Cursor's `"Monthly, …"`) still count
 *  toward fullness and caps, not weekly reset ordering. start/auto.rs `is_weekly_reset` has the
 *  same rule. */
function isWeeklyReset(m: Meter): boolean {
  if (m.key === 'week') return true;
  if (!m.key.startsWith('model:')) return false;
  if (m.key.slice('model:'.length).includes(':')) return false;
  const w = m.window.trim().toLowerCase();
  return w.startsWith('weekly') || w === '' || m.window === m.key;
}

/** Whether `m` is a monthly budget limit (`"Monthly, …"`), used by `pickByPace` when an account
 *  has no weekly limit. start/auto.rs `is_monthly_reset` has the same rule. */
function isMonthlyReset(m: Meter): boolean {
  return !isWeeklyReset(m) && m.window.trim().toLowerCase().startsWith('monthly');
}

const PACE_MIN_HOURS = 1;
const WEEK_HOURS = 7 * 24;
const MONTH_HOURS = 30 * 24;
const HOUR_MS = 3_600_000;
const PACE_ACTIVE_MS = 15 * 60 * 1000;

interface PaceCandidate {
  name: string;
  on: string | null;
  usageCap?: number | null;
  buffer?: number | null;
  active: number;
  lastStarted: number;
}

/** Scores a measured candidate for `pace`: tightest per-budget sustainable burn rate, scaled by
 *  short-window headroom and damped by active/recent sessions (start/auto.rs `pace_score`). */
function paceScore(meters: Meter[], cap: number, active: number, now: number): { score: number; reset: number | null } {
  const weekly = meters.filter(isWeeklyReset);
  const monthly = meters.filter(isMonthlyReset);
  const budget = weekly.length > 0 ? weekly : monthly;
  const shortPct = meters.filter((m) => !isWeeklyReset(m) && !isMonthlyReset(m)).reduce((hi, m) => Math.max(hi, m.percent), 0);
  let baseRate = cap / WEEK_HOURS;
  let reset: number | null = null;
  if (budget.length > 0) {
    const defaultHours = weekly.length > 0 ? WEEK_HOURS : MONTH_HOURS;
    const started = budget.filter((m) => !(m.model !== null && m.resetsAt === null && m.percent === 0));
    const activeBudget = started.length > 0 ? started : budget;
    const limiting = activeBudget
      .map((m) => {
        const r = m.resetsAt !== null && m.resetsAt > now ? m.resetsAt : null;
        const hours = r !== null ? Math.max((r - now) / HOUR_MS, PACE_MIN_HOURS) : defaultHours;
        return { rate: Math.max(0, cap - m.percent) / hours, reset: r, percent: m.percent };
      })
      .sort((a, b) => a.rate - b.rate || b.percent - a.percent || (a.reset ?? Infinity) - (b.reset ?? Infinity))[0];
    baseRate = limiting.rate;
    reset = limiting.reset;
  }
  const shortHeadroom = Math.max(0, cap - shortPct) / cap;
  return { score: (baseRate * shortHeadroom) / (1 + active), reset };
}

/** Picks a member by burn-rate pace (start/auto.rs `pace_pick_indexed`). */
function pickByPace(candidates: PaceCandidate[], usage: Usage[], now: number): { index: number; pick: AutoPick } | null {
  const measured: { index: number; name: string; clear: boolean; full: number; score: number; reset: number | null; last: number }[] = [];
  const unknown: { index: number; c: PaceCandidate }[] = [];
  for (let i = 0; i < candidates.length; i++) {
    const c = candidates[i];
    const u = usage.find((x) => x.account === c.name);
    if (u?.needsSignIn) continue;
    const meters = u ? metersFor(u, c.on) : [];
    if (meters.length === 0) {
      unknown.push({ index: i, c });
      continue;
    }
    const cap = capOf(c.usageCap);
    const full = Math.max(...meters.map((m) => m.percent));
    const clear = !meters.some((m) => near(m, c.usageCap)) && full < bufferLine(c.usageCap, c.buffer);
    const { score, reset } = paceScore(meters, cap, c.active, now);
    measured.push({ index: i, name: c.name, clear, full, score, reset, last: c.lastStarted });
  }
  const clear = measured.filter((m) => m.clear).sort((a, b) => b.score - a.score || a.last - b.last || a.index - b.index);
  if (clear.length > 0) return { index: clear[0].index, pick: { account: clear[0].name, reason: 'pace', resetsAt: clear[0].reset } };
  if (unknown.length > 0) {
    unknown.sort((a, b) => a.c.lastStarted - b.c.lastStarted || a.index - b.index);
    return { index: unknown[0].index, pick: { account: unknown[0].c.name, reason: 'first', resetsAt: null } };
  }
  if (measured.length > 0) {
    measured.sort((a, b) => a.full - b.full || a.last - b.last || a.index - b.index);
    return { index: measured[0].index, pick: { account: measured[0].name, reason: 'room', resetsAt: null } };
  }
  return candidates[0] ? { index: 0, pick: { account: candidates[0].name, reason: 'first', resetsAt: null } } : null;
}

function sessionMatchesMember(
  s: { account: string; model?: string | null },
  m: { account: StartAccount; explicitModel: string | null; checkModel: string | null },
  pool: { account: StartAccount; explicitModel: string | null; checkModel: string | null }[],
): boolean {
  if (s.account !== m.account.name) return false;
  const peers = pool.filter((x) => x.account.name === m.account.name);
  if (peers.length <= 1) return true;
  const target = (x: { explicitModel: string | null; checkModel: string | null }) => x.explicitModel ?? x.checkModel;
  const mine = target(m);
  if (!s.model) return !mine;
  const sm = s.model.toLowerCase();
  if (peers.some((x) => target(x)?.toLowerCase() === sm)) return mine?.toLowerCase() === sm;
  const bestLen = peers.reduce((hi, x) => {
    const t = target(x);
    return t && modelMatches(s.model!, t) ? Math.max(hi, t.length) : hi;
  }, 0);
  return bestLen > 0 ? !!mine && modelMatches(s.model, mine) && mine.length === bestLen : !mine;
}

function pickByUsage(candidates: UsageCandidate[], usage: Usage[], now: number): { index: number; pick: AutoPick } | null {
  const measured: { index: number; name: string; preferred: boolean; full: number; near: boolean; reset: number | null; line: number }[] = [];
  const unknown: { index: number; c: UsageCandidate }[] = [];
  for (let i = 0; i < candidates.length; i++) {
    const c = candidates[i];
    const u = usage.find((x) => x.account === c.name);
    if (u?.needsSignIn) continue;
    const meters = u ? metersFor(u, c.on) : [];
    if (meters.length === 0) {
      unknown.push({ index: i, c });
      continue;
    }
    const resets = meters.filter((m) => isWeeklyReset(m) && m.resetsAt !== null && m.resetsAt > now).map((m) => m.resetsAt as number);
    measured.push({
      index: i,
      name: c.name,
      preferred: c.preferred,
      full: Math.max(...meters.map((m) => m.percent)),
      near: meters.some((m) => near(m, c.usageCap)),
      reset: resets.length > 0 ? Math.min(...resets) : null,
      line: bufferLine(c.usageCap, c.buffer),
    });
  }
  const leastFull = (pool: typeof measured) => {
    const m = pool.reduce((best, x) => (x.full < best.full ? x : best));
    return { index: m.index, pick: { account: m.name, reason: 'room' as const, resetsAt: null } };
  };
  const best = (pool: typeof measured) => {
    const soon = pool.filter((m) => m.reset !== null && m.full < m.line).sort((a, b) => (a.reset as number) - (b.reset as number) || a.full - b.full);
    return soon.length > 0 ? { index: soon[0].index, pick: { account: soon[0].name, reason: 'reset' as const, resetsAt: soon[0].reset } } : leastFull(pool);
  };
  for (const pref of [true, false]) {
    const roomy = measured.filter((m) => m.preferred === pref && !m.near);
    if (roomy.length > 0) return best(roomy);
    const waiting = unknown.find((x) => x.c.preferred === pref);
    if (waiting) return { index: waiting.index, pick: { account: waiting.c.name, reason: 'first', resetsAt: null } };
  }
  if (measured.length > 0) return leastFull(measured);
  const firstIdx = candidates.findIndex((c) => c.preferred);
  const idx = firstIdx >= 0 ? firstIdx : 0;
  return candidates[idx] ? { index: idx, pick: { account: candidates[idx].name, reason: 'first', resetsAt: null } } : null;
}

/**
 * The account Auto starts, for a session on `model` (null for each account's default; else only
 * the accounts whose command line takes it, `offersModel`). Only the limits each account's model spends count, so an account out
 * of Fable can still start Opus, and an account at its `usageCap` (90% by default) of one of them has no room. Preferred
 * accounts with room go first, then a preferred one without numbers yet, then the others the
 * same way, and only when all are near a limit the least full of them. Among accounts with
 * room, the one whose weekly limit resets soonest wins, so no week's room goes unused, while its
 * fullest limit is under `usageCap` less its `buffer` (`BUFFER`); without such a reset, the one
 * whose fullest limit is least full. Signed-out accounts are passed over. Null when no account can start a
 * session.
 */
export function autoPick(accounts: StartAccount[], usage: Usage[], now: number, model: string | null = null, autoGroup?: RoutingGroup | null, lanes: Lane[] = []): AutoPick | null {
  if (autoGroup) return pickFromGroup(autoGroup, accounts, usage, now, model, null, lanes);
  const preferred = preferredNames(accounts);
  const refused = refusedAccounts(lanes, now);
  const matching = startable(accounts).filter((a) => model === null || offersModel(a, model));
  const unrefused = matching.filter((a) => !refused.has(a.name));
  const pool = unrefused.length > 0 ? unrefused : matching;
  const candidates = pool.map((a) => ({ name: a.name, preferred: preferred.includes(a.name), on: model ?? a.defaultModel, usageCap: a.usageCap, buffer: a.buffer }));
  return pickByUsage(candidates, usage, now)?.pick ?? null;
}

/** The account and model a routing group picks now (start/groups.rs `pick_from_group`). */
export function pickFromGroup(
  group: RoutingGroup,
  accounts: StartAccount[],
  usage: Usage[],
  now: number,
  model: string | null = null,
  avoid: Harness | null = null,
  lanes: Lane[] = [],
  reviewsOnly = false,
): AutoPick | null {
  const can = startable(accounts);
  const refused = refusedAccounts(lanes, now);
  const preferred = preferredNames(can);
  const explicitMembers = group.members.length > 0;
  // A fallback group's order is its preference, so the first harness gets no more.
  const equal = group.strategy === 'fallback';
  const rawMembers = explicitMembers
    ? group.members.map((m) => ({ account: m.account, model: m.model?.trim() || null, effort: m.effort?.trim() || null, preferred: true }))
    : can.map((a) => ({ account: a.name, model: null, effort: null, preferred: equal || preferred.includes(a.name) }));
  const askedModel = model?.trim() || null;
  const members = rawMembers.flatMap((m) => {
    const a = can.find((x) => x.name === m.account);
    if (!a) return [];
    if (askedModel && !offersModel(a, askedModel)) return [];
    const explicit = askedModel ?? m.model;
    if (explicit && !offersModel(a, explicit)) return [];
    const checkModel = explicit ?? a.defaultModel;
    const u = usage.find((x) => x.account === a.name);
    const usable = !u?.needsSignIn && !refused.has(a.name);
    const spent = u ? metersFor(u, checkModel) : [];
    const roomy = usable && spent.every((x) => !near(x, a.usageCap));
    // Room short of its buffer, or no numbers yet.
    const clear = roomy && spent.every((x) => x.percent < bufferLine(a.usageCap, a.buffer));
    return [{ account: a, preferred: m.preferred, explicitModel: explicit, effort: m.effort, checkModel, roomy, clear, usable }];
  });
  if (members.length === 0) return null;
  const roomy = members.filter((m) => m.roomy);
  let pool = roomy.length > 0 ? roomy : members.filter((m) => m.usable);
  if (pool.length === 0) pool = members;
  if (avoid && pool.some((m) => m.account.harness !== avoid)) {
    pool = pool.filter((m) => m.account.harness !== avoid);
  }
  const byUsage = (slice: typeof pool): AutoPick | null => {
    const res = pickByUsage(
      slice.map((m) => ({ name: m.account.name, preferred: m.preferred, on: m.checkModel, usageCap: m.account.usageCap, buffer: m.account.buffer })),
      usage,
      now,
    );
    if (!res) return null;
    const chosen = slice[res.index];
    return { ...res.pick, account: chosen.account.name, model: chosen.explicitModel, effort: chosen.effort };
  };
  const allLocal = targetLanes(lanes)
    .flatMap((l) => l.sessions)
    .filter((s) => !s.visitor);
  const recent = allLocal.filter((s) => (reviewsOnly ? !!s.helper?.pr : !s.helper));
  const lastMember = (m: (typeof pool)[number]) =>
    Math.max(0, ...recent.filter((s) => sessionMatchesMember(s, m, pool)).map((s) => s.startedAt ?? s.lastActivity));
  if (group.strategy === 'pace') {
    const activeMember = (m: (typeof pool)[number]) =>
      allLocal.filter((s) => {
        if (!sessionMatchesMember(s, m, pool)) return false;
        const at = s.startedAt ?? s.lastActivity;
        return (s.live && s.status === 'working') || (at > 0 && at <= now && now - at < PACE_ACTIVE_MS);
      }).length;
    const res = pickByPace(
      pool.map((m) => ({
        name: m.account.name,
        on: m.checkModel,
        usageCap: m.account.usageCap,
        buffer: m.account.buffer,
        active: activeMember(m),
        lastStarted: lastMember(m),
      })),
      usage,
      now,
    );
    if (!res) return null;
    const chosen = pool[res.index];
    return { ...res.pick, account: chosen.account.name, model: chosen.explicitModel, effort: chosen.effort };
  }
  if (group.strategy === 'alternate-harness') {
    const harnesses: Harness[] = [];
    for (const m of pool) {
      if (!harnesses.includes(m.account.harness)) harnesses.push(m.account.harness);
    }
    const lastHarness = (h: Harness) => Math.max(0, ...recent.filter((s) => s.harness === h).map((s) => s.startedAt ?? s.lastActivity));
    const chosenHarness = harnesses.reduce((best, h) => (lastHarness(h) < lastHarness(best) ? h : best));
    return byUsage(pool.filter((m) => m.account.harness === chosenHarness));
  }
  if (group.strategy === 'round-robin') {
    const chosen = pool.reduce((best, m) => (lastMember(m) < lastMember(best) ? m : best));
    return { account: chosen.account.name, reason: 'first', resetsAt: null, model: chosen.explicitModel, effort: chosen.effort };
  }
  if (group.strategy === 'fallback') {
    // The members in their order, each until it's within its buffer; once every one is, the
    // buffers are the sessions' running there, so the most room.
    const first = pool.find((m) => m.clear);
    return first ? { account: first.account.name, reason: 'first', resetsAt: null, model: first.explicitModel, effort: first.effort } : byUsage(pool);
  }
  return byUsage(pool);
}
