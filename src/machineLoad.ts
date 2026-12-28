// How busy a machine is, as it reads itself (the engine's load.rs): its words and bars for the
// windows, how full its disk is, and the other machine the quick panel offers when the one a start
// goes to is strained. A
// strained machine starts a session as slowly as it does everything else, so a calm one that has
// the same repo is offered, on one key, never switched to by itself: the worktree you picked, its
// changes and its terminal are where they are. A start moved to another machine (that one, or one
// picked in the machine menu) finds its repo there by the same rule (`sameRepo`).

import { shortOf } from './devices';
import { repoKey } from './quick';
import type { DeviceView, Disk, Lane, Load, LoadLevel } from './types';

/** Takes the machine the quick panel offers (`calmerMachine`), with the start's repo there. */
export const CALMER_CHORD = 'Shift+Cmd+D';

export const LOAD_WORDS: Record<LoadLevel, string> = { calm: 'Calm', busy: 'Busy', strained: 'Strained' };

/** How much of their time a load's CPUs were in use over the last five minutes, in percent: what
 *  its level goes by. Null where the machine doesn't say (an older build, or its server just
 *  started), which goes by its load average. */
function cpuUsed(l: Load): number | null {
  return l.cpuIdle == null ? null : 100 - l.cpuIdle;
}

/** What a load's level means, for the card on its tag (LoadTag.tsx), as far as it was measured:
 *  a machine that says nothing of its CPUs (an older build on Windows) goes by its memory alone.
 *  Then its disk, once it's getting full. */
export function loadSays(l: Load): string {
  const disk = l.disk?.level === 'strained' ? ' Its disk is almost full: a build or a session writing there may fail.' : l.disk?.level === 'busy' ? ' Its disk is getting full.' : '';
  return levelSays(l) + disk;
}

function levelSays(l: Load): string {
  if (l.perCpu === null && cpuUsed(l) === null) {
    if (l.level === 'calm') return 'Memory enough. Windows keeps no load average, so how busy its CPUs are isn’t known.';
    return l.level === 'busy' ? 'Memory is getting short. Windows keeps no load average, so its CPUs aren’t counted.' : 'Memory is critical: everything on it waits, a new session too.';
  }
  if (l.level === 'calm') return 'CPUs to spare and memory enough: a session started on it gets going at once.';
  return l.level === 'busy' ? 'Its CPUs are mostly in use, or memory is getting short, but it keeps up.' : 'Its CPUs have next to nothing to spare, or memory is critical: everything on it waits, a new session too.';
}

/** What the card on a load's tag is headed with: its level, or its disk when that's almost full
 *  and the machine otherwise isn't strained. */
export function loadHead(l: Load, name: string): string {
  if (l.level !== 'strained' && l.disk?.level === 'strained') return `${name}’s disk is almost full`;
  return `${name} is ${l.level}`;
}

/** What the usage bar's tag says in words, when it says any: that this machine is strained, or
 *  that its disk is almost full. Otherwise it's an icon alone, which opens the same card. */
export function loadAlert(l: Load): string | null {
  if (l.level === 'strained') return 'Machine strained';
  return l.disk?.level === 'strained' ? 'Disk almost full' : null;
}

/** The higher of a load's level and its disk's: what the usage bar's tag is colored by. */
export function loadWorst(l: Load): LoadLevel {
  const disk = l.disk?.level ?? 'calm';
  return LEVELS.indexOf(disk) > LEVELS.indexOf(l.level) ? disk : l.level;
}

const LEVELS: readonly LoadLevel[] = ['calm', 'busy', 'strained'];

/** One of a load's bars on its card: how full its CPUs, memory or disk are. */
export interface LoadMeter {
  key: 'cpu' | 'memory' | 'disk';
  label: string;
  /** How much of the bar is filled, 0 to 100; null for one that wasn't measured, which has
   *  words alone. */
  fill: number | null;
  /** Beside the bar: "40%", or "42×" for CPUs asked for more than they can do, by a load average. */
  value: string;
  /** Under it, in plain words: "All 10 busy, 41 more tasks waiting for each". */
  detail: string;
  level: LoadLevel;
}

/** A load's CPUs, memory and disk as bars, each full as far as that one is: the CPUs as how many of
 *  them are busy, and how many tasks wait for each once all of them are. */
export function loadMeters(l: Load): LoadMeter[] {
  const meters = [cpuMeter(l), memoryMeter(l)];
  if (l.disk) meters.push(diskMeter(l.disk));
  return meters;
}

function cpuMeter(l: Load): LoadMeter {
  const level = l.cpuLevel ?? l.level;
  const p = l.perCpu;
  const used = cpuUsed(l);
  if (used !== null) {
    const busy = Math.round((used * l.cpus) / 100);
    const tasks = p === null ? 0 : Math.round(p - 1);
    const all = tasks < 1 ? `All ${l.cpus} busy` : `All ${l.cpus} busy, ${tasks} more ${tasks === 1 ? 'task' : 'tasks'} waiting for each`;
    // All of them by their time, not the count: 75% of two CPUs rounds to two.
    const detail = busy === 0 ? `Next to nothing on its ${l.cpus} CPUs` : used >= 95 ? all : `About ${busy} of its ${l.cpus} CPUs busy`;
    return { key: 'cpu', label: 'CPUs', fill: used, value: `${used}%`, detail, level };
  }
  if (p === null) return { key: 'cpu', label: 'CPUs', fill: null, value: '', detail: `${l.cpus} CPUs; Windows keeps no load average`, level: 'calm' };
  if (p < 1) {
    const busy = Math.round(p * l.cpus);
    const detail = busy === 0 ? `Next to nothing on its ${l.cpus} CPUs` : `About ${busy} of its ${l.cpus} CPUs busy`;
    return { key: 'cpu', label: 'CPUs', fill: p * 100, value: `${Math.round(p * 100)}%`, detail, level };
  }
  // Its load per CPU is a tenth under 2 and whole from there (load.rs `rounded`).
  const waiting = Math.round((p - 1) * 10) / 10;
  const detail = p < 2 ? `All ${l.cpus} busy, some work waiting its turn` : `All ${l.cpus} busy, ${waiting} more ${waiting === 1 ? 'task' : 'tasks'} waiting for each`;
  return { key: 'cpu', label: 'CPUs', fill: 100, value: `${p}×`, detail, level };
}

function memoryMeter(l: Load): LoadMeter {
  // A machine of an older build sends no level of its own for memory: short is busy.
  const level = l.memoryLevel ?? (l.memoryShort ? 'busy' : 'calm');
  const says = level === 'strained' ? 'critical' : level === 'busy' || l.memoryShort ? 'getting short' : 'enough';
  if (l.memoryFree === null) return { key: 'memory', label: 'Memory', fill: null, value: '', detail: l.memoryShort ? 'Getting short' : 'Not read', level };
  return { key: 'memory', label: 'Memory', fill: 100 - l.memoryFree, value: `${100 - l.memoryFree}%`, detail: `${l.memoryFree}% free, ${says}`, level };
}

function diskWarning(d: Disk): string {
  return d.level === 'strained' ? ', almost full' : d.level === 'busy' ? ', getting full' : '';
}

function diskMeter(d: Disk): LoadMeter {
  const used = d.size > 0 ? Math.max(0, Math.min(100, ((d.size - d.free) / d.size) * 100)) : 0;
  return { key: 'disk', label: 'Disk', fill: used, value: `${Math.round(used)}%`, detail: `${diskBytes(d.free)} free of ${diskBytes(d.size)}${diskWarning(d)}`, level: d.level };
}

/** A disk's bytes as Finder counts them, in thousands: "8.3 GB", "120 GB", "1.2 TB". */
export function diskBytes(bytes: number): string {
  const gb = bytes / 1e9;
  if (gb >= 1000) return `${(gb / 1000).toFixed(1)} TB`;
  if (gb >= 10) return `${Math.round(gb)} GB`;
  return `${gb.toFixed(1)} GB`;
}

/** Bytes a second, in thousands as a disk's are: "310 KB/s", "4.2 MB/s", "1.1 GB/s". */
export function byteRate(perSecond: number): string {
  const kb = Math.round(perSecond / 1e3);
  if (kb < 1000) return `${kb} KB/s`;
  const mb = perSecond / 1e6;
  if (mb < 9.95) return `${mb.toFixed(1)} MB/s`;
  return mb < 999.5 ? `${Math.round(mb)} MB/s` : `${(mb / 1e3).toFixed(1)} GB/s`;
}

/** A load's numbers, for a tooltip: "45% of its 10 CPUs busy, 40% of memory free, 120 GB of disk
 *  free". */
export function loadNumbers(l: Load): string {
  const parts: string[] = [];
  const used = cpuUsed(l);
  if (used !== null) parts.push(`${used}% of its ${l.cpus} CPUs busy`);
  else if (l.perCpu !== null) parts.push(`load ${l.perCpu} per CPU of ${l.cpus}`);
  if (l.memoryFree !== null) parts.push(`${l.memoryFree}% of memory free`);
  if (l.memoryShort) parts.push('memory getting short');
  if (l.disk) parts.push(`${diskBytes(l.disk.free)} of disk free${diskWarning(l.disk)}`);
  return parts.join(', ');
}

/** A machine's load in a sentence: "Mac mini is strained: 95% of its 10 CPUs busy, 40% of memory
 *  free." */
export function loadSentence(l: Load, name: string): string {
  const numbers = loadNumbers(l);
  return `${name} is ${l.level}${numbers ? `: ${numbers}` : ''}.`;
}

/** What most needs attention in the heartbeat's compact load section. */
export function loadSummary(l: Load): string {
  const level = loadWorst(l);
  const used = cpuUsed(l);
  if (level === 'calm') return l.perCpu === null && used === null ? 'Memory pressure is low. CPU load is unavailable.' : 'The machine has room for more work.';
  const strained = level === 'strained';
  const reasons: string[] = [];
  if ((l.cpuLevel ?? l.level) === level && (used !== null || (l.perCpu ?? 0) >= 1)) reasons.push(strained ? 'The CPUs have next to nothing to spare.' : 'The CPUs are mostly in use.');
  if ((l.memoryLevel ?? (l.memoryShort ? 'busy' : 'calm')) === level) reasons.push(strained ? 'Memory pressure is critical.' : 'Memory is getting short.');
  if (l.disk?.level === level) reasons.push(strained ? 'The disk is almost full.' : 'The disk is getting full.');
  return reasons.join(' ') || loadSays(l);
}

/** Short enough to sit beside the number in a single row. */
export function meterNote(m: LoadMeter, l: Load): string {
  const used = cpuUsed(l) ?? (l.perCpu === null ? null : Math.min(l.perCpu, 1) * 100);
  if (m.key === 'cpu' && used !== null) return `${Math.round((used * l.cpus) / 100)} of ${l.cpus} busy`;
  if (m.key === 'memory' && l.memoryFree !== null) return `${l.memoryFree}% free`;
  if (m.key === 'disk' && l.disk) return `${diskBytes(l.disk.free)} free`;
  return m.fill === null ? 'Unavailable' : m.detail;
}

/** A machine the quick panel offers to start on instead. */
export interface Calmer {
  /** Its short id; null for this machine. */
  on: string | null;
  name: string;
  load: Load;
  /** Where the start goes there: a worktree of the same repo, or its chats for a chat. */
  lane: Lane;
}

/** A machine a start could go to: this one (`on` null) or a linked one. */
interface Candidate {
  on: string | null;
  name: string;
  load: Load | null | undefined;
  lanes: readonly Lane[];
}

/** The GitHub repos a lane's checkout is of: its slug, and the one GitHub has now when it was
 *  renamed, lowercased. */
function slugsOf(l: Pick<Lane, 'repoSlug' | 'repoSlugNow'>): string[] {
  return [l.repoSlug, l.repoSlugNow].filter((x): x is string => !!x).map((x) => x.toLowerCase());
}

/** Whether `l` is a checkout of the same repo as `of`: the same GitHub repo when `of` has one,
 *  whatever each machine calls it, else a folder of the same name in the same project. */
function sameRepo(l: Lane, of: Pick<Lane, 'project' | 'repo' | 'repoSlug' | 'repoSlugNow'>): boolean {
  const slugs = slugsOf(of);
  if (slugs.length > 0) return slugsOf(l).some((x) => slugs.includes(x));
  return slugsOf(l).length === 0 && repoKey(l) === repoKey(of);
}

/**
 * Another machine to start on while the one a start goes to (`to.on`, null for this one) is
 * strained: one that's calm, has the start's repo (its main checkout there when it has one) or
 * chats for a chat, and can be started on from here (connected, taking remote control). The one
 * whose CPUs are least in use first. None while the start's machine isn't strained, or has no repo picked, or no other
 * machine is calm: a busy one would only trade one wait for another.
 */
export function calmerMachine(
  to: { on: string | null; lane: Pick<Lane, 'project' | 'repo' | 'repoSlug' | 'repoSlugNow' | 'startsChats'> | null },
  here: { name: string; load: Load | null | undefined; lanes: readonly Lane[] },
  macs: readonly DeviceView[],
  macLanes: readonly Lane[],
): Calmer | null {
  const lane = to.lane;
  if (!lane) return null;
  const candidates: Candidate[] = [
    { on: null, name: here.name, load: here.load, lanes: here.lanes },
    ...macs.filter((d) => d.online && d.remoteControl).map((d) => ({ on: d.short, name: d.name, load: d.load, lanes: macLanes.filter((l) => shortOf(l.id) === d.short) })),
  ];
  const from = to.on === null ? candidates[0] : (candidates.find((c) => c.on === to.on) ?? { load: macs.find((d) => d.short === to.on)?.load });
  if (from.load?.level !== 'strained') return null;
  const found: Calmer[] = [];
  for (const c of candidates) {
    if (c.on === to.on || c.load?.level !== 'calm') continue;
    const repo = lane.startsChats ? [] : c.lanes.filter((l) => !l.startsChats && sameRepo(l, lane));
    const there = lane.startsChats ? c.lanes.find((l) => l.startsChats) : (repo.find((l) => l.origin === 'main') ?? repo[0]);
    if (there) found.push({ on: c.on, name: c.name, load: c.load, lane: there });
  }
  // One that says nothing of its CPUs is taken as neither the calmest nor the busiest of the calm.
  const used = (c: Calmer) => cpuUsed(c.load) ?? (c.load.perCpu ?? 0.5) * 100;
  found.sort((a, b) => used(a) - used(b));
  return found[0] ?? null;
}

/** The quick panel's pick once you move its start to another machine (`onto`, null for this one),
 *  as a repo's key after `repoPrefix`: the repo of `shown`, the worktree it was going to start in,
 *  as that machine has it (`sameRepo`), in the same project before another. For Codealong's own
 *  source only a worktree that is Codealong's counts, a fork of it too. Null, for that machine's own
 *  default, from a chat or nothing, or a repo it hasn't got: Improve Codealong then starts nowhere,
 *  as it would here without the source. `here` are this machine's worktrees and `there` your other
 *  machines' (each id `@<short>:…`). */
export function repoOnMachine(shown: Lane | null, onto: string | null, here: readonly Lane[], there: readonly Lane[], repoPrefix: string): string | null {
  if (!shown || shown.startsChats) return null;
  const lanes = (onto ? there.filter((l) => shortOf(l.id) === onto) : here).filter((l) => !l.startsChats && (!shown.codealong || l.codealong));
  const same = lanes.filter((l) => sameRepo(l, shown));
  const to = same.find((l) => l.project === shown.project) ?? same[0] ?? (shown.codealong ? lanes[0] : undefined);
  return to ? `${repoPrefix}${repoKey(to)}` : null;
}
