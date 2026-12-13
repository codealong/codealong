// Orchestrators in the windows (the engine's schedules/orchestrate.rs): a bot that keeps watch over
// a project's sessions, or every project's without one of its own (All projects'), for you. Any
// bot can: Keeps watch over, in its settings (BotDialog.tsx, `watchChoices`), has its schedule
// wake that bot, taking the watch over from the bot that kept it (`keepWatch`); a new bot picking
// one is filled in as an orchestrator (calls.rs `bot_template`). Its session leads the Sessions of
// what it keeps watch over, under no worktree and never among the sessions it watches. The watch
// is a schedule, so looking now and stopping it are schedule changes (`scheduleOp`).

import { scheduleOp } from './api';
import type { MenuAction } from './contextMenu';
import { saysNothing } from './listening';
import { ALL_PROJECTS } from './quick';
import { errorText, type Report } from './report';
import type { Lane, ScheduleItem, Session, TranscriptItem } from './types';

/** What an orchestrator keeps watch over, in a word or two. */
export function scopeWords(project: string | null | undefined): string {
  return project ?? ALL_PROJECTS;
}

function sameProject(a: string | null | undefined, b: string | null | undefined): boolean {
  return (a ?? '').toLowerCase() === (b ?? '').toLowerCase();
}

/** The orchestrators' sessions a view's Sessions leads with: under a project, its orchestrator's;
 *  under All projects, every one, All projects' first and then by project. From every worktree,
 *  since an orchestrator's session lives among Codealong's chats, in no project. */
export function orchestratorsIn<T extends { lane: Lane; session: Session }>(rows: T[], current: string): T[] {
  const all = current === ALL_PROJECTS;
  return rows
    .filter((r) => r.session.orchestrator && !r.session.archived && (all || sameProject(r.session.orchestrator.project, current)))
    .sort((a, b) => (a.session.orchestrator?.project ?? '').localeCompare(b.session.orchestrator?.project ?? ''));
}

/** The rows that lead a view's Sessions, under Bots: the bots it lists (`botRows`), then the
 *  orchestrators' sessions (`orchestratorsIn`) but those whose bot is listed already, each session
 *  once. An orchestrator's bot keeps its session among Codealong's chats, in no project, so under a
 *  project its session is listed for the project it keeps watch over. */
export function leadRows<T extends { lane: Lane; session: Session }>(bots: readonly T[], rows: T[], listed: readonly { id: string }[], current: string): T[] {
  return [...bots, ...orchestratorsIn(rows, current).filter((r) => !listed.some((b) => b.id === r.session.bot?.id))];
}

/** The orchestrator for a scope, on or not, as the Schedules view has it. */
export function orchestratorFor(items: ScheduleItem[] | undefined, project: string | null): ScheduleItem | undefined {
  return items?.find((i) => i.orchestrates && sameProject(i.orchestrates.project, project));
}

/** Whether a scope's orchestrator runs: there, not paused, not finished, and its bot's schedules
 *  not paused (orchestrate.rs `on_in`). */
export function orchestratorOn(item: ScheduleItem | undefined): boolean {
  return !!item && !item.paused && !item.botPaused && item.finished == null;
}

/** The watch a bot keeps, on or not: the schedule that wakes it when something it keeps watch over
 *  needs a look. */
export function watchOf(items: ScheduleItem[] | undefined, bot: string): ScheduleItem | undefined {
  return bot ? items?.find((i) => i.orchestrates && i.run.to === 'bot' && i.run.bot === bot) : undefined;
}

/** What a bot keeps watch over, as Keeps watch over has it: a project's name, All projects, or
 *  '' for nothing. */
export function watchValue(item: ScheduleItem | undefined): string {
  return item?.orchestrates ? scopeWords(item.orchestrates.project) : '';
}

/** The sessions in no project, as the engine names them (board.rs `ELSEWHERE`): All projects' to
 *  keep watch over, never one of their own. */
const ELSEWHERE = 'Elsewhere';

/** What Bot settings offers a bot to keep watch over: nothing, All projects (every project without a
 *  bot keeping watch of its own, and the sessions in none), and each of your projects, one another
 *  bot keeps watch over saying which, as this one takes it over from that one. */
export function watchChoices(projects: readonly { name: string }[] | undefined, items: ScheduleItem[] | undefined, bots: readonly { id: string; name: string }[], bot: string): { id: string; label: string }[] {
  const keeper = (project: string | null) => {
    const kept = orchestratorFor(items, project);
    return kept && kept.run.to === 'bot' && kept.run.bot !== bot ? bots.find((b) => b.id === kept.run.bot)?.name : undefined;
  };
  const choice = (project: string | null) => {
    const other = keeper(project);
    return { id: scopeWords(project), label: `Keeps watch over ${scopeWords(project)}${other ? ` (${other} does now)` : ''}` };
  };
  const mine = (projects ?? []).map((p) => p.name).filter((n) => n !== ELSEWHERE);
  return [{ id: '', label: 'Keeps watch over no project' }, choice(null), ...mine.map(choice)];
}

/** Has bot `bot` keep watch over `to` (`watchValue`'s words) where it kept watch over `was`: the
 *  scope's schedule wakes it, taken over from the bot that kept it (orchestrate.rs `Op::Orchestrate`),
 *  or, for nothing, the watch it kept is removed. */
export function keepWatch(bot: string, was: ScheduleItem | undefined, to: string): Promise<unknown> {
  // With no bot named, the engine would make one of its own to keep watch.
  if (!bot || to === watchValue(was)) return Promise.resolve();
  if (!to) return was ? scheduleOp({ op: 'remove', id: was.id }) : Promise.resolve();
  return scheduleOp({ op: 'orchestrate', project: to === ALL_PROJECTS ? null : to, bot });
}

/** Whether a session is one an orchestrator keeps going itself, from before orchestrators woke a
 *  bot (another Mac's, of a build from then): marking it done or archiving it would only have its
 *  next look start another, so its orchestrator is turned off in their place. Its bot's session is
 *  marked done as any bot's is, its next look starting another from its notes. */
export function keptByOrchestrator(s: Session): boolean {
  return !!s.orchestrator && !s.bot;
}

/** What a session's menu offers for the watch it keeps: look now, start its session afresh, and
 *  stop: a bot stops keeping watch, its session and notes kept, or for an orchestrator that keeps
 *  its session going itself (`keptByOrchestrator`), in Mark as done's place (menus.ts `done`,
 *  ⇧⌘E), its session is marked done. None for any other session. */
export function orchestratorActions(s: Session, report: Report): { look?: MenuAction; fresh?: MenuAction; turnOff?: MenuAction } {
  const o = s.orchestrator;
  if (!o || s.archived) return {};
  const fail = (e: unknown) => report.error(errorText(e));
  const words = scopeWords(o.project);
  return {
    look: o.paused ? undefined : { label: 'Look now', run: () => void scheduleOp({ op: 'run', id: o.schedule }).then(() => report.info(`The orchestrator for ${words} looks once its turn has ended.`), fail) },
    fresh: o.paused ? undefined : { label: 'Start afresh', run: () => void scheduleOp({ op: 'fresh', id: o.schedule }).then(() => report.info(`A new session takes over for ${words}, going on from its notes.`), fail) },
    // A bot stops keeping watch, as Keeps watch over in its settings does; one from before bots
    // is turned off, its session marked done.
    turnOff: s.bot
      ? { label: 'Stop keeping watch', run: () => void scheduleOp({ op: 'remove', id: o.schedule }).then(() => report.info(`${s.bot?.name} no longer keeps watch over ${words}. Its session and notes are kept.`), fail) }
      : { label: 'Turn off orchestrator', run: () => void scheduleOp({ op: 'pause', id: o.schedule, paused: true }).then(() => report.info(`The orchestrator for ${words} is off: its session is marked done, and its notes are kept for when it's started again.`), fail) },
  };
}

/** The paragraph that ends Codealong's message for a schedule's run, saying which schedule it's
 *  from (runner.rs `prompt_of`), whatever the schedule tells it before (its prompt can be edited).
 *  A fresh session's first prompt is recorded as yours, so it's told by it; a stopped one's
 *  resumed with it comes as Codealong's (`send::by_codealong`), as do the rest. */
const FROM_SCHEDULE = /\n\nThis comes from the schedule “[^\n]*$/;

/** Whether `text` ends with Codealong's schedule-run paragraph (`FROM_SCHEDULE`). */
export function isScheduleText(text: string): boolean {
  return FROM_SCHEDULE.test(text);
}

/** Whether an item is the opening prompt of a scheduled session, recorded as yours though
 *  Codealong sent it (`FROM_SCHEDULE`). */
export function isScheduleStart(it: TranscriptItem): boolean {
  return it.kind === 'you' && isScheduleText(it.text);
}

/** An orchestrator's conversation with each run that found nothing to tell you folded into a
 *  line: Codealong's message that woke it, what it did, and its reply, a dash (listening.ts
 *  `saysNothing`), as skills/codealong/references/orchestrate.md asks it to answer then, which the
 *  engine says as its headline (board.rs `quiet_orchestrator`). Such runs in a row fold into one
 *  line. A run that told you something, asked you something (a question and your answers stay in
 *  view), or that's still going, stays as it is. */
export function foldQuietRuns(items: TranscriptItem[], fromStart: boolean): TranscriptItem[] {
  // Codealong's messages, and the session's very first prompt where the page begins with it, the
  // run that started it.
  const startsRun = (it: TranscriptItem, i: number) => it.kind === 'codealong' || (fromStart && i === 0 && isScheduleStart(it));
  const out: TranscriptItem[] = [];
  // The line the last run folded into, while nothing has come after it.
  let fold: { line: TranscriptItem; runs: number } | null = null;
  for (let i = 0; i < items.length; ) {
    const it = items[i];
    // A run is what Codealong told it and everything up to the next message to it.
    let end = i + 1;
    if (startsRun(it, i)) while (end < items.length && !['codealong', 'you', 'peer'].includes(items[end].kind)) end++;
    const run = items.slice(i, end);
    // Its last step: a reply that ends it, or a call it's still making.
    const last = [...run].reverse().find((x) => x.kind === 'agent' || x.kind === 'tool');
    const asked = run.some((x) => x.questions?.length || x.answers);
    const quiet = startsRun(it, i) && !asked && last?.kind === 'agent' && saysNothing(last.text);
    if (!quiet) {
      out.push(...run);
      fold = null;
    } else if (fold) {
      fold.runs += 1;
      fold.line.text = `Looked ${fold.runs} times: nothing new`;
    } else {
      fold = { line: { at: it.at, kind: 'note', text: 'Looked: nothing new', failed: false, cursor: it.cursor, n: it.n }, runs: 1 };
      out.push(fold.line);
    }
    i = end;
  }
  return out;
}
