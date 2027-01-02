// Schedules as the Schedules view says them (ui/SchedulesView.tsx, ui/SchedulePanel.tsx,
// ui/ScheduleDialog.tsx): what a run came to, when one comes next, what a schedule does, which
// schedule a session came from, and a new schedule's draft. What's due and what a run does are the
// engine's (src-tauri/crates/engine/src/schedules/); these only say it.

import { dateText, resetsPhrase } from './format';
import { ALL_ROWS, groupRows, groupsOf, placeBy, placeIn, type GroupBy, type Grouped, type Place, type ScheduleGroupBy } from './groups';
import { homeOf, sessionHomes, type Placed } from './lanes';
import { ALL_PROJECTS, laneGroups } from './quick';
import type { BotItem, DevicesView, Emblem, Lane, Schedule, ScheduleItem, ScheduleOutcome, ScheduleRunsOn, ScheduleWhen, UnreadSchedule } from './types';

export const OUTCOME_WORD: Record<ScheduleOutcome, string> = {
  started: 'Started',
  sent: 'Sent',
  resumed: 'Went on',
  ran: 'Ran',
  queued: 'Waiting',
  skipped: 'Skipped',
  missed: 'Missed',
  failed: 'Failed',
};

export const OUTCOME_ICON: Record<ScheduleOutcome, string> = {
  started: 'player-play',
  sent: 'send',
  resumed: 'player-play',
  ran: 'check',
  queued: 'hourglass',
  skipped: 'arrow-back-up',
  missed: 'moon',
  failed: 'alert',
};

/** How a run went, as its dot in the panel's list and its tick over the list (ui/ScheduleRuns.tsx)
 *  say it: it did what it's for, it waits for its session, it did nothing, or it failed. */
export type RunTone = 'done' | 'waits' | 'none' | 'failed';

export const OUTCOME_TONE: Record<ScheduleOutcome, RunTone> = {
  started: 'done',
  sent: 'done',
  resumed: 'done',
  ran: 'done',
  queued: 'waits',
  skipped: 'none',
  missed: 'none',
  failed: 'failed',
};

/** Why a run ran, where that says more than the time it was due, which its line in the panel shows
 *  already: a watch's find, an event, Run now. A time's run is "9:00" or "9:00, late" (runner.rs
 *  `due_jobs`): none, and whether it was late. Sent once its session's turn ended, it's "its 9:00
 *  run", which its line leaves to its time but its opened line says, its time being later.
 *  `line` is it as the run's line says it: a watch's one find without the "Its watch found: " every
 *  run of a watch starts with (runner.rs `watch_in`). */
export function runReason(why: string): { why: string | null; line: string | null; late: boolean } {
  const said = why.trim();
  const m = /^(its )?\d{1,2}:\d{2}(?: run)?(, late)?$/.exec(said);
  if (m) return { why: m[1] ? said : null, line: null, late: !!m[2] };
  return { why: said || null, line: said.replace(/^Its watch found: /, '') || null, late: false };
}

/** The day a run was on, as the panel's list of runs heads a day's first: Today, Yesterday, the
 *  weekday in the week before, else the date. */
export function runDay(at: number, now: number): string {
  const start = (t: number) => {
    const d = new Date(t);
    d.setHours(0, 0, 0, 0);
    return d;
  };
  const day = start(at);
  const today = start(now);
  // Whole days between the two midnights, rounded for the hour a clock change takes or gives.
  const back = Math.round((today.getTime() - day.getTime()) / 86_400_000);
  if (back <= 0) return 'Today';
  if (back === 1) return 'Yesterday';
  if (back < 7) return dateText(day, { weekday: 'short' });
  return dateText(day, { month: 'short', day: 'numeric' });
}

/** A run's time of day, on the clock a schedule's times are written on (`9:00`, `21:30`: rule.rs
 *  `clock`), so a run reads against the time it was for. */
export function runClock(at: number): string {
  const d = new Date(at);
  return `${d.getHours()}:${String(d.getMinutes()).padStart(2, '0')}`;
}

/** How many of its times a line stands for, when several in a row were skipped for the same reason
 *  (`12 times since 13:05`), with the day the first was on where that's another; null for one run. */
export function runTimes(r: Pick<ScheduleItem['runs'][number], 'at' | 'times' | 'since'>, now: number): string | null {
  if (!r.times || r.times < 2 || r.since == null) return null;
  const day = runDay(r.since, now);
  const on = day === runDay(r.at, now) ? '' : `${day === 'Yesterday' ? 'yesterday' : day} `;
  return `${r.times} times since ${on}${runClock(r.since)}`;
}

/** What a schedule watches for, as its glyph: a clock for times, an eye for a watch, a bolt for
 *  what happens on the board or a script's fire, a gauge for an account's spare usage. */
export function whenIcon(when: ScheduleWhen): string {
  switch (when.kind) {
    case 'time':
      return 'clock';
    case 'watch':
      return 'eye';
    case 'event':
    case 'fired':
      return 'bolt';
    case 'spare':
      return 'gauge';
  }
}

/** When it runs next, as its row says it: `in 42m`, `Fri 9:00 AM`; `Paused`, or nothing for one
 *  that runs only when something happens, or that's finished. A time that's come and not yet run
 *  is `due now`. */
/** The accessible label for a schedule's row in SchedulesView. Non-orchestrators use their stored
 *  name directly. A project orchestrator keeping its generated `<Project> orchestrator` name
 *  already says its scope, so it needs no suffix; All projects and custom-named orchestrators
 *  append `, for <scope>` (avoiding substring matches that could hide the project). */
export function scheduleRowLabel(s: Pick<ScheduleItem, 'name' | 'orchestrates'>): string {
  if (!s.orchestrates) return s.name;
  const project = s.orchestrates.project?.trim();
  const norm = (t: string) => t.trim().split(/\s+/).join(' ').toLowerCase();
  if (project && norm(s.name) === norm(`${project} orchestrator`)) return s.name;
  return `${s.name}, for ${project || ALL_PROJECTS}`;
}

/** Where the shell commands an agent gave a schedule stand with you (`Schedule.commandAsk`): they
 *  wait for you to allow them, or you said no, and nothing runs it either way. None for one you
 *  allowed, or made yourself. */
export function commandStand(s: Pick<ScheduleItem, 'commandAsk'>): { denied: boolean; text: string; title: string } | null {
  if (!s.commandAsk) return null;
  return s.commandAsk.deniedAt != null
    ? { denied: true, text: 'Not allowed', title: 'You didn’t allow the shell command an agent gave it, so it doesn’t run' }
    : { denied: false, text: 'Waits for your OK', title: 'It doesn’t run until you allow the shell command an agent gave it' };
}

/** What the strip over a schedule's panel says of one with no time it runs next: how it runs. */
const UNTIMED: Partial<Record<ScheduleWhen['kind'], string>> = { fired: 'Runs when it’s fired', spare: 'Waits for an account with room' };

/** When it runs next: on its row in the list (`Next in 2h`, `Looks in 5m`, `Paused`), or at the
 *  start of the strip over its panel (SchedulePanel.tsx), where Next is the queue's button beside
 *  it, so the words say what comes next (`Next run in 2h`, `Next look in 5m`) and why none comes
 *  where that's so, as the panel's tag does (`Finished`, `Can’t run`, `Paused`). One on spare
 *  usage has a chance, not a time: an account's room may go to other work before then. */
export function nextWords(item: Pick<ScheduleItem, 'paused' | 'nextAt' | 'when' | 'finished' | 'problem' | 'commandAsk'>, now: number, on: 'row' | 'strip' = 'row'): string {
  const strip = on === 'strip';
  if (item.finished != null) return strip ? 'Finished' : '';
  // The row's chip says it there.
  const stand = commandStand(item);
  if (stand) return strip ? stand.text : '';
  if (strip && item.problem) return 'Can’t run';
  if (item.paused) return 'Paused';
  if (item.nextAt == null) return strip ? (UNTIMED[item.when.kind] ?? '') : '';
  const watch = item.when.kind === 'watch';
  if (item.nextAt <= now) return watch ? 'Looks now' : 'Due now';
  const at = resetsPhrase(item.nextAt, now);
  if (item.when.kind === 'spare') return `Next chance ${at}`;
  if (strip) return `${watch ? 'Next look' : 'Next run'} ${at}`;
  return watch ? `Looks ${at}` : `Next ${at}`;
}

/** Whether its row says its watch's last look failed: not once it's paused or finished, or the bot
 *  it wakes is paused or archived, when a look runs nothing. */
export function lookFailed(s: Pick<ScheduleItem, 'when' | 'check' | 'paused' | 'botPaused' | 'finished'>): boolean {
  return s.when.kind === 'watch' && s.check?.ok === false && !s.paused && !s.botPaused && s.finished == null;
}

/** What it does, in a few words: `New session in web on Auto`, `Sends to “Fix the header”`,
 *  `Wakes the bot “Security obligations”`. The folder's own name, as its worktree's row says it:
 *  where it runs here, for one whose repo's checkout is elsewhere on this machine than on the one
 *  it came from. */
export function doesWords(s: Pick<ScheduleItem, 'run' | 'runsIn' | 'thread'>, sessionTitle: (key: string) => string | null, botName: (id: string) => string | null = () => null): string {
  const r = s.run;
  const folder = (s.runsIn ?? r.folder).trim();
  const name = folder ? (folder.split('/').filter(Boolean).pop() ?? folder) : 'a chat';
  const on = r.account.trim() || 'Auto';
  switch (r.to) {
    case 'new':
      return `New session in ${name}${r.worktree ? ', a new worktree each time,' : ''} on ${on}`;
    case 'thread':
      return `Keeps one session going in ${name} on ${on}`;
    case 'session': {
      // Gone, moved, or went on as a copy: prefer the resolved `thread` when set.
      const title = (s.thread ? sessionTitle(s.thread) : null) ?? sessionTitle(r.session);
      return title ? `Sends to “${title}”` : `Sends to a session that’s gone, so a new one starts in ${name}`;
    }
    case 'bot': {
      const bot = botName(r.bot ?? '');
      return bot ? `Wakes the bot “${bot}”` : 'Wakes a bot that’s gone';
    }
    case 'command': {
      const cmd = (r.command ?? '').trim().replace(/\s+/g, ' ');
      const short = cmd.length > 50 ? `${cmd.slice(0, 49).trimEnd()}…` : cmd;
      return folder ? `Runs \`${short}\` in ${name}` : `Runs \`${short}\``;
    }
  }
}

/** Whether a schedule runs once and is then finished: one told to stop after its first run
 *  (`once`), or one at a `once <date>` time, told by its first word as the engine reads a time
 *  (rule.rs `parse`). */
export function runsOnce(s: Pick<Schedule, 'once' | 'when'>): boolean {
  return !!s.once || (s.when.kind === 'time' && /^[\s,]*once(?=[\s,]|$)/i.test(s.when.rule));
}

/** How the Schedules view orders what it lists (its View menu, SchedulesView.tsx
 *  `SCHEDULE_SORTS`): the next run soonest first, the latest run first, the newest first, or by
 *  name. */
export type ScheduleSort = 'next' | 'last' | 'added' | 'name';

/** Smaller first, two that are the same (two never coming, say) kept in their order. */
const ascending = (a: number, b: number) => (a === b ? 0 : a < b ? -1 : 1);

/** When its time next comes, for the order: a watch's `nextAt` is its next look, not a run, and a
 *  paused one's doesn't come. */
const comes = (x: ScheduleItem) => (x.when.kind === 'time' && !x.paused ? (x.nextAt ?? Infinity) : Infinity);

/** Each order as a comparison. The ones it can't tell apart (no time to say, never run) come in
 *  the order they were made, which the file's isn't always: one your machines share is added to
 *  it as it arrives. */
const BY: Record<ScheduleSort, (a: ScheduleItem, b: ScheduleItem) => number> = {
  next: (a, b) => ascending(comes(a), comes(b)),
  last: (a, b) => ascending(-(a.runs[0]?.at ?? -Infinity), -(b.runs[0]?.at ?? -Infinity)),
  added: (a, b) => ascending(-a.createdAt, -b.createdAt),
  name: (a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base', numeric: true }),
};
const SORTED = (sort: ScheduleSort) => (a: ScheduleItem, b: ScheduleItem) => BY[sort](a, b) || ascending(a.createdAt, b.createdAt);

/** The Schedules view's lists: the schedules that go on running; the ones still to run that run
 *  once (`runsOnce`: a follow-up an agent left itself, mostly), apart so they don't crowd the
 *  rest; the paused ones, one-offs among them, which nothing runs until they're turned back on,
 *  and with them the ones whose commands you didn't allow;
 *  each in the order picked (`ScheduleSort`), by default the next to come first and the ones with
 *  no time to say (a watch, an event) after, as they were made; and the finished ones, the latest
 *  to finish first whatever the order, which the view folds away. */
export function scheduleSections(items: ScheduleItem[], sort: ScheduleSort = 'next'): { active: ScheduleItem[]; oneOff: ScheduleItem[]; paused: ScheduleItem[]; finished: ScheduleItem[] } {
  const off = (x: ScheduleItem) => x.paused || !!commandStand(x)?.denied;
  const running = items.filter((x) => x.finished == null && !off(x));
  return {
    active: running.filter((x) => !runsOnce(x)).sort(SORTED(sort)),
    oneOff: running.filter(runsOnce).sort(SORTED(sort)),
    paused: items.filter((x) => x.finished == null && off(x)).sort(SORTED(sort)),
    finished: items.filter((x) => x.finished != null).sort((a, b) => (b.finished ?? 0) - (a.finished ?? 0)),
  };
}

/** One of the Schedules view's sections, as Group by groups them: the ones that go on running
 *  (Repeating), the one-offs, the paused, the finished; with no groups, every one that isn't
 *  finished, under no heading (`ALL_ROWS`). */
export interface ScheduleSection {
  id: 'active' | 'oneOff' | 'paused' | 'finished' | typeof ALL_ROWS;
  rows: ScheduleItem[];
}

/** The section with a heading that folds which schedule `id` is listed in: Repeating (`active`),
 *  One-off, Paused, or Kept by their harnesses (`harness`, by its key). None for a finished one,
 *  which Finished shows on its own, nor for no schedule. Selected, or moved into it while it's
 *  folded, it opens: the schedule selected never folds away. */
export function foldingSectionOf(sections: readonly ScheduleSection[], harness: readonly { key: string }[], id: string | null): Exclude<ScheduleSection['id'], 'finished'> | 'harness' | null {
  if (id == null) return null;
  if (harness.some((h) => h.key === id)) return 'harness';
  const at = sections.find((x) => x.rows.some((r) => r.id === id))?.id;
  return at && at !== 'finished' ? at : null;
}

/** What the Schedules view lists, in order: its sections, and grouped by project, repo, worktree
 *  or bot (groups.ts) when the view is, the pinned groups first with the ones that go on running,
 *  and the one-offs, the paused and the finished each grouped among themselves. With no groups,
 *  every one that isn't finished is in one section, in the order picked, which the view lists
 *  under no heading (`ALL_ROWS`). */
export interface ScheduleListing {
  sections: ScheduleSection[];
  grouped: Grouped<ScheduleSection, ScheduleItem> | null;
}

/** Where a schedule goes when grouped by project, repo, worktree, or the bot it wakes (none for
 *  one that wakes none, or a bot that's gone). */
export function schedulePlace(s: Pick<ScheduleItem, 'run' | 'runsIn' | 'worktree' | 'orchestrates'>, lanes: Lane[], by: GroupBy, bots: readonly BotItem[] | undefined): Place {
  const none = { key: '', lane: null, repo: null, project: null };
  if (by === 'bot') {
    const bot = botWoken(s, bots);
    return bot ? { ...none, key: bot.id, bot: { id: bot.id, name: bot.name, face: bot.face } } : none;
  }
  if (by === 'project') {
    const project = scheduleProject(s, lanes, bots);
    return project ? { ...none, key: project, project } : none;
  }
  return placeIn(scheduleLane(s, lanes, bots), by);
}

export interface ScheduleGrouping {
  by: ScheduleGroupBy;
  /** Every worktree on the board, for where each schedule runs (`scheduleLane`). */
  lanes: Lane[];
  /** The bots on the board, for where a schedule that wakes one goes (`scheduleLane`), and its
   *  group by bot. */
  bots?: readonly BotItem[];
  /** Custom user group order for `by`; alphabetical by default. */
  order?: readonly string[];
  /** The groups opened past `GROUP_SHOWN`. */
  opened: ReadonlySet<string>;
  /** A search found them: every group lists all of its own. */
  whole: boolean;
  /** One that never folds away: the one picked, or one with a session at work or waiting on you
   *  under it (boardLists.ts `scheduleAtWork`). */
  awake?: (item: ScheduleItem) => boolean;
}

export function scheduleListing(items: ScheduleItem[], sort: ScheduleSort, group: ScheduleGrouping): ScheduleListing {
  const { active, oneOff, paused, finished } = scheduleSections(items, sort);
  if (group.by === 'flat') {
    const sections: ScheduleSection[] = [
      { id: ALL_ROWS, rows: [...active, ...oneOff, ...paused].sort(SORTED(sort)) },
      { id: 'finished', rows: finished },
    ];
    return { sections, grouped: null };
  }
  const sections: ScheduleSection[] = [
    { id: 'active', rows: active },
    { id: 'oneOff', rows: oneOff },
    { id: 'paused', rows: paused },
    { id: 'finished', rows: finished },
  ];
  const by = placeBy(group.by);
  const grouped = by
    ? groupRows(sections, by, (x) => schedulePlace(x, group.lanes, by, group.bots), {
        order: group.order,
        opened: group.opened,
        whole: group.whole,
        awake: ([x]) => !!group.awake?.(x),
        apart: (id) => id !== 'active',
      })
    : null;
  return { sections, grouped };
}

/** The schedule the view shows until one is picked: the first it lists, which is another than the
 *  first there is when that one runs once, is paused or finished, or isn't in the first group. */
export function firstSchedule(listing: ScheduleListing): ScheduleItem | null {
  const rows = listing.grouped ? groupsOf(listing.grouped).flatMap((g) => g.rows) : listing.sections.flatMap((s) => s.rows);
  return rows[0] ?? null;
}

/** The machines a schedule that runs on one of yours may prefer, for its dialog's menu: none in
 *  particular, this one, and your other machines (not phones, which run nothing). One it prefers
 *  that's no longer linked stays, so saving doesn't change it unasked. */
export function preferOptions(devices: DevicesView | null, prefer: string): { id: string; label: string }[] {
  const out = [{ id: '', label: 'No machine in particular' }];
  if (devices?.me.key) out.push({ id: devices.me.key, label: `This machine, ${devices.me.name}` });
  for (const d of devices?.devices ?? []) if (d.kind === 'mac') out.push({ id: d.key, label: d.name });
  if (prefer && !out.some((o) => o.id === prefer)) out.push({ id: prefer, label: 'A machine that’s no longer linked' });
  return out;
}

/** Whether a schedule's dialog asks which of your machines run it: once you've linked another,
 *  or for one that already runs on them. */
export function asksRunsOn(devices: DevicesView | null, runsOn: ScheduleRunsOn | undefined): boolean {
  return (runsOn?.kind ?? 'this') !== 'this' || (!!devices?.enabled && devices.devices.some((d) => d.kind === 'mac'));
}

/** The schedule each session came from, by its key: the session a run started or sent to, and
 *  the session a schedule keeps going. The latest run's schedule wins a session two ran. */
export function scheduleBySession(items: ScheduleItem[] | undefined): Map<string, { id: string; name: string }> {
  const out = new Map<string, { id: string; name: string; at: number }>();
  for (const s of items ?? []) {
    const note = (key: string | undefined, at: number) => {
      if (!key) return;
      const had = out.get(key);
      if (!had || had.at < at) out.set(key, { id: s.id, name: s.name, at });
    };
    for (const r of s.runs) if (r.outcome === 'started' || r.outcome === 'resumed') note(r.session, r.at);
    if (s.run.to !== 'session' || s.runs.length > 0) note(s.thread, 0);
  }
  return new Map([...out].map(([k, { id, name }]) => [k, { id, name }]));
}

/** A new schedule, as the dialog starts one: weekdays at 9, a new session each time, in the
 *  worktree you're on (none for a chat). */
export function blankSchedule(folder: string): Schedule {
  return {
    id: '',
    name: '',
    paused: false,
    when: { kind: 'time', rule: 'weekdays 9:00' },
    onlyIf: '',
    run: { to: 'new', session: '', folder, worktree: false, account: '', model: null, effort: null, place: null, prompt: '', freshAfter: '' },
    quiet: false,
    overlap: 'skip',
    catchUp: 'once',
    perDay: null,
    notes: false,
    createdAt: 0,
    updatedAt: 0,
    once: false,
  };
}

/** A schedule as it's saved from an item on the board: the item's own fields, without what the
 *  board adds to say how it's going. */
export function scheduleOf(item: ScheduleItem): Schedule {
  return {
    id: item.id,
    name: item.name,
    paused: item.paused,
    when: item.when,
    onlyIf: item.onlyIf,
    run: item.run,
    quiet: item.quiet,
    overlap: item.overlap,
    catchUp: item.catchUp,
    perDay: item.perDay ?? null,
    notes: item.notes,
    createdAt: item.createdAt,
    updatedAt: item.updatedAt,
    createdBy: item.createdBy,
    runsOn: item.runsOn,
    once: item.once ?? false,
    // An orchestrator stays one through an edit: the engine turns down its event without it.
    ...(item.orchestrates ? { orchestrates: item.orchestrates } : {}),
  };
}

/** What `codealong schedule fire` is written as for a schedule, for the dialog to show. */
export function fireCommand(name: string): string {
  const quoted = /^[\w.-]+$/.test(name) ? name : `"${name.replace(/(["\\$`])/g, '\\$1')}"`;
  return `codealong schedule fire ${quoted} --key <what it's for> --title <what happened>`;
}

/** The worktrees a schedule can be in, as its dialog offers them: this Mac's on the board, but
 *  not Codealong's chats (a schedule in no worktree is one of those). */
export function scheduleLanes(lanes: Lane[]): Lane[] {
  return lanes.filter((l) => !l.device && !l.hidden && !l.startsChats && l.path);
}

/** The sessions a schedule can send to, as its dialog offers them: this Mac's, the ones in its
 *  worktree apart and first, the latest first in each. An archived one is offered only when it's
 *  the one already picked. */
export function scheduleSessions(lanes: Lane[], folder: string, keep: string): { here: Placed[]; rest: Placed[] } {
  const all = [...sessionHomes(lanes.filter((l) => !l.device)).values()].filter((p) => !p.session.archived || p.session.key === keep).sort((a, b) => b.session.lastActivity - a.session.lastActivity);
  const inFolder = (p: Placed) => !!folder && !p.lane.startsChats && p.lane.path === folder;
  return { here: all.filter(inFolder), rest: all.filter((p) => !inFolder(p)) };
}

/** The worktree a session works in, for a schedule that sends to it: where its watch and Only if
 *  run, and the project it's listed in. None for a chat or a session that's gone. */
export function sessionFolder(lanes: Lane[], key: string): string {
  const home = homeOf(lanes, key);
  return home && !home.lane.device && !home.lane.startsChats ? home.lane.path : '';
}

/** The project a schedule is in, for the Schedules view to list it under: its worktree's, else
 *  the project of the session it sends to, or of the bot it wakes. None for a chat of its own, or a
 *  worktree that's gone. */
export function scheduleProject(s: Pick<ScheduleItem, 'run' | 'runsIn' | 'worktree' | 'orchestrates'>, lanes: Lane[], bots: readonly BotItem[] | undefined): string | null {
  // An orchestrator's is the project it keeps watch over; All projects' is in none.
  if (s.orchestrates) return s.orchestrates.project ?? null;
  const lane = scheduleLane(s, lanes, bots);
  // A bot whose worktree isn't on the board here still says its project.
  return lane ? (lane.project ?? null) : (botWoken(s, bots)?.project ?? null);
}

/** The worktree a schedule runs in, on this Mac: the one the engine found for its folder
 *  (`worktree`: a folder written from your home, `~/code/atlas`, as one your machines share writes
 *  it, is read only there), else the one at its folder's path, else the worktree of the session it
 *  sends to, or the one the bot it wakes starts its sessions in: what it does goes on there. None
 *  for a chat of its own, or a worktree that's gone. What Group by puts it under, and what says
 *  its project (`scheduleProject`). */
export function scheduleLane(s: Pick<ScheduleItem, 'run' | 'runsIn' | 'worktree'>, lanes: Lane[], bots: readonly BotItem[] | undefined): Lane | null {
  const folder = s.runsIn ?? s.run.folder;
  const here = (l: Lane) => !l.device && !l.startsChats;
  const lane = (s.worktree ? lanes.find((l) => here(l) && l.id === s.worktree) : undefined) ?? (folder ? lanes.find((l) => here(l) && l.path === folder) : undefined);
  if (lane) return lane;
  const bot = botWoken(s, bots)?.worktree;
  if (bot) return lanes.find((l) => here(l) && l.id === bot) ?? null;
  const home = s.run.to === 'session' ? homeOf(lanes, s.run.session) : null;
  return home && !home.lane.device && !home.lane.startsChats ? home.lane : null;
}

/** The bot a schedule wakes (`To::Bot`), while it's on the board. */
export function botWoken(s: Pick<ScheduleItem, 'run'>, bots: readonly BotItem[] | undefined): BotItem | undefined {
  return s.run.to === 'bot' && s.run.bot ? bots?.find((b) => b.id === s.run.bot) : undefined;
}

/** What marks a schedule on its row (SchedulesView.tsx) and in its panel's head
 *  (SchedulePanel.tsx): the emblem of what it actually wakes, or an icon where there is none.
 *  - `new` / `thread`: the schedule's own emblem, which its sessions inherit.
 *  - `bot`: the face of the bot it wakes, else the robot icon when the bot has no face (or is gone).
 *  - `session`: the target session's emblem as resolved by the engine (`publish.rs`
 *    `apply_schedule_emblems`, which follows moves, handovers, archived targets, and replacements).
 *  - `command`: the terminal icon (runs a shell command, with no agent session). */
export type ScheduleMark =
  | { kind: 'emblem'; emblem: Emblem; of: string }
  | { kind: 'icon'; icon: string; title: string };

export function scheduleMark(
  s: Pick<ScheduleItem, 'id' | 'run' | 'emblem'>,
  ctx: {
    botOf?: (id: string) => BotItem | undefined;
  } = {},
): ScheduleMark | null {
  const to = s.run.to;
  if (to === 'command') {
    return { kind: 'icon', icon: 'terminal', title: 'Runs a shell command' };
  }
  if (to === 'bot') {
    const bot = s.run.bot ? ctx.botOf?.(s.run.bot) : undefined;
    const face = bot ? bot.face : s.emblem;
    if (face) return { kind: 'emblem', emblem: face, of: bot?.id ?? s.run.bot ?? s.id };
    return { kind: 'icon', icon: 'robot', title: bot ? `Wakes ${bot.name}` : 'Wakes a bot' };
  }
  if (to === 'session') {
    return s.emblem ? { kind: 'emblem', emblem: s.emblem, of: s.run.session || s.id } : null;
  }
  return s.emblem ? { kind: 'emblem', emblem: s.emblem, of: s.id } : null;
}

/** Where a new schedule starts: the worktree selected, when it's in the project shown, else the
 *  one the quick panel would start in there (a pinned one, else the latest repo's main checkout);
 *  in no project under All projects with none selected. */
export function newScheduleFolder(lanes: Lane[], project: string, selected: Lane | null, pinned: string[]): string {
  const mine = scheduleLanes(lanes);
  // The selection may be a copy of the board's worktree (boardLists.ts `unarchived`).
  const here = selected && mine.find((l) => l.id === selected.id);
  if (here && (project === ALL_PROJECTS || here.project === project)) return here.path;
  if (project === ALL_PROJECTS) return '';
  return laneGroups(mine.filter((l) => l.project === project), pinned)[0]?.lanes[0]?.path ?? '';
}

/** A run waiting for a session's turn to end, which shows under its box (WaitingRuns.tsx): a
 *  schedule's that keeps the session going or sends to it, or what was sent to a bot whose session
 *  it is, with why each came and when the first waited from. */
export interface WaitingRun {
  /** The schedule's or the bot's id, which Send now and Drop take (`schedule_op`). */
  id: string;
  kind: 'schedule' | 'bot';
  name: string;
  /** What goes to the session: the schedule's prompt, or what was sent to the bot. */
  text: string;
  why: string[];
  at: number;
}

/** What waits for a session's turn to end (runner.rs `Queued`), as the board has it: the schedules
 *  that keep it going or send to it (`ScheduleItem.thread`), and the bot whose session it is. */
export function waitingRunsFor(schedules: readonly ScheduleItem[] | undefined, bots: readonly BotItem[] | undefined, key: string): WaitingRun[] {
  const out: WaitingRun[] = [];
  for (const i of schedules ?? []) {
    if (i.thread === key && i.queued) out.push({ id: i.id, kind: 'schedule', name: i.name, text: i.run.prompt, why: i.queued.why, at: i.queued.at });
  }
  for (const b of bots ?? []) {
    if (b.session === key && b.queued) out.push({ id: b.id, kind: 'bot', name: b.name, text: (b.queued.messages ?? []).join('\n\n'), why: b.queued.why, at: b.queued.at });
  }
  return out.sort((a, b) => a.at - b.at);
}


/** A schedule in schedules.json this version can't read (schedules/unread.rs), as the list selects
 *  it: by a key no schedule's id nor a harness's key has. */
export const unreadKey = (u: Pick<UnreadSchedule, 'id' | 'entry'>) => `unread:${u.id ?? `#${u.entry}`}`;

/** What one this version can't read is called: its name, else its id, else where it is. */
export const unreadName = (u: Pick<UnreadSchedule, 'id' | 'name' | 'entry'>) => u.name ?? u.id ?? `Entry ${u.entry} of schedules.json`;
