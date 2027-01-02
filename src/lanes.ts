// Lanes on the board: their bays, seen through the age and status filters, and their sessions sorted.
// The engine sets a lane's bay and headline from all of its sessions; when a filter hides some
// of them, the lane's status and sentence are worked out again from what's left, with the same
// rules as the engine (board/headlines.rs, `bay_of` and `headline`). As there, a reusable
// worktree's sessions from before its latest work (`earlier`) are left out of its status, as
// archived ones are.

import { shortOf } from './devices';
import { agoPhrase, duration, withTimes } from './format';
import type { InsightLabel } from './insights';
import { pagedMidturn } from './raised';
import { resetsPhrase } from './format';
import type { Bay, Lane, Need, Pr, PrItem, PrSession, Raised, Session, SessionLimit, SideGlance, Status, WaitingHelpers } from './types';
import type { PrSessionsElsewhere } from './boardLists';

/** The status filter an agent falls under, for the statuses that have one. */
export const AGENT_BAY: Partial<Record<Status, Bay>> = { needs: 'needs', error: 'needs', working: 'working', unread: 'unread' };
/** How urgent a status is, as the engine ranks it. Idle and stopped rank the same: a Codex
 *  thread is never stopped, so telling them apart would only sort the harnesses apart. */
const URGENCY: Record<Status, number> = { needs: 0, error: 1, working: 2, unread: 3, idle: 4, stopped: 4 };

/** An agent in the worktree it runs in: a row in Sessions. */
export type AgentItem = { kind: 'agent'; key: string; lane: Lane; session: Session };
/** A worktree's heading in Sessions grouped by worktree, which is selected for its panel. */
export type LaneItem = { kind: 'lane'; key: string; lane: Lane };
/** Something you can select in Sessions. */
export type BoardRow = AgentItem | LaneItem;
/** A status the sidebar narrows the board to: agents in one state, or worktrees whose PR is in
 *  review or needs work. Several narrow it to what's in any of them; none, to nothing. */
export type Filter = Bay | 'work';

export type ListedSession = Pick<Session, 'status'> & Partial<Pick<Session, 'paged' | 'bot' | 'aside' | 'reading' | 'waitingHelpers' | 'snoozedUntil'>>;

/** A session can need you while its turn goes on. A page comes first. A bot's questions
 *  wait from the newest open one, as between turns (Session::midturn_wait). */
export function midturnWait(s: ListedSession): number | null {
  if (pagedMidturn(s)) return s.paged!.at;
  return s.status === 'working' && s.bot?.current && !heldBack(s) ? (s.bot.askedAt ?? null) : null;
}

const needsMidturn = (s: ListedSession) => midturnWait(s) != null;

/** When a session began waiting on you, for one that needs you, as the engine has it
 *  (`waiting_since`): Needs you is a queue, the longest wait first, so a new one can't keep
 *  pushing an old one down. */
export function waitingSince(s: Session): number | null {
  return s.status === 'needs' || s.status === 'error' ? (s.statusSince ?? s.lastActivity) : midturnWait(s);
}

/** When a session's status began, as it's listed (when it asked for you, or when its earliest
 *  active reporting helper began). */
export const statusAt = (s: Session) => midturnWait(s) ?? (waitingOnHelpers(s) && s.waitingHelpers!.since > 0 ? s.waitingHelpers!.since : (s.statusSince ?? s.lastActivity));

/** Since when a working session has worked on what you last asked, as the engine counts it: a
 *  prompt sent while it works goes on in the same status. Null when its status doesn't say. */
export const workingSince = (s: Session) => (waitingOnHelpers(s) ? (s.waitingHelpers!.since > 0 ? s.waitingHelpers!.since : null) : s.statusSince != null ? Math.max(s.statusSince, s.lastPromptAt) : null);

/** A helper whose turns are for what it helps, not for you: every helper but one you're talking
 *  to (`Helper.yours`), which is listed and waits on you as a session of yours does. The
 *  engine's `Session::helps_an_agent` says the same. */
export function helpsAnAgent(s: Pick<Session, 'helper'>): boolean {
  return s.helper != null && !s.helper.yours;
}

/** A helper or a headless run that doesn't need you: what started it waits on it, not you, so
 *  it's out of its worktree's status, the bar, the mark and the queues, and Sessions lists it
 *  under the session it works for (`workingFor`), or counts it there. One that needs you (a call
 *  to allow, a question, an error) waits on you as any session does, and so does a helper you're
 *  talking to (`helpsAnAgent`). The engine's `Session::unattended` says the same. */
export function unattended(s: Pick<Session, 'helper' | 'headless' | 'status' | 'paged'>): boolean {
  return (helpsAnAgent(s) || !!s.headless) && s.status !== 'needs' && s.status !== 'error' && !s.paged;
}

/** Set aside for its side conversation (board.rs `apply_aside`): it still needs you, but waits on
 *  the side conversation first, so it's listed and drawn with what's working, waiting, out of
 *  every queue, until that's done. */
export function setAside(s: Pick<Session, 'status' | 'aside'>): boolean {
  return s.aside != null && s.status === 'needs';
}

/** Its turn just ended, and Codealong waits a moment for Jev's read of its reply
 *  (`Session.reading`, board.rs `apply_read_wait`): listed with what's working, out of every queue,
 *  so it goes straight to where the read puts it rather than to Your turn and then Needs you. Not
 *  once it's anything but Your turn, as marking it seen here makes it ahead of the engine. */
export function readingReply(s: Pick<Session, 'status' | 'reading'>): boolean {
  return s.reading != null && s.status === 'unread';
}

/** Kept out of what waits on you for now, whatever its status: snoozed, set aside for its side
 *  conversation, or waiting for Jev's read of its reply (`readingReply`). The engine's
 *  `Session::held_back` says the same. */
export function heldBack(s: Pick<Session, 'snoozedUntil' | 'aside' | 'status' | 'reading'>): boolean {
  return s.snoozedUntil != null || s.aside != null || readingReply(s);
}

/** Idle or stopped only in that its own turn ended while reporting helpers it started are still
 *  active (`Session.waitingHelpers`, board/overlays.rs `apply_waiting_helpers`): listed with
 *  working and drawn waiting, unless snoozed. The engine's `Session::waiting_on_helpers` says the
 *  same. */
export function waitingOnHelpers(s: Pick<Session, 'status'> & Partial<Pick<Session, 'waitingHelpers' | 'snoozedUntil'>>): boolean {
  return s.waitingHelpers != null && (s.status === 'idle' || s.status === 'stopped') && s.snoozedUntil == null;
}

/** How a session describes the active reporting helpers it waits on (`Session.waitingHelpers`),
 *  mirroring `board/headlines.rs` `waiting_helpers_words`. */
export function waitingHelpersWords(w: Pick<WaitingHelpers, 'working' | 'waiting'>): string {
  const total = w.working + w.waiting;
  const base = total === 1 ? 'Waiting on 1 helper' : `Waiting on ${total} helpers`;
  if (w.waiting === 0) return base;
  if (total === 1) return `${base} · needs you`;
  return `${base} · ${w.waiting} ${w.waiting === 1 ? 'needs' : 'need'} you`;
}

/** The status a session is listed under: one that asks for you while working is with what
 *  needs you (`midturnWait`), and one set aside, waiting for Jev's read of its reply, or
 *  waiting on active reporting helpers with what's working (`setAside`, `readingReply`,
 *  `waitingOnHelpers`). */
export function listedStatus(s: ListedSession): Session['status'] {
  if (needsMidturn(s)) return 'needs';
  return setAside(s) || readingReply(s) || waitingOnHelpers(s) ? 'working' : s.status;
}

/** Snoozed and not running: it waits apart until its time, out of Needs you and Your turn, as on
 *  the floating bar. A running one stays with Working. */
export function snoozedApart<S extends Pick<Session, 'status'> & { snoozedUntil?: number | null }>(s: S): s is S & { snoozedUntil: number } {
  return s.snoozedUntil != null && s.status !== 'working';
}

/** The session a helper or a headless run works for, by its key: the one whose agent started it
 *  as a helper, or the one a headless run came from, which for one Codealong saw running is the
 *  session whose command ran it (board.rs `started_by`). */
export function workingFor(s: Pick<Session, 'helper' | 'headless' | 'origin'>): string | undefined {
  return s.helper?.parent ?? (s.headless ? s.origin?.key : undefined);
}

/** The session Sessions lists `s` under when that's listed: the one it works for (`workingFor`),
 *  else, with `started` (Sessions' Started sessions), the one whose agent started it as a
 *  session of yours (`codealong start`, a task the Claude app offered). A fork stays apart. */
export function listedUnder(s: Pick<Session, 'helper' | 'headless' | 'origin'>, started: boolean): string | undefined {
  return workingFor(s) ?? (started && s.origin?.how === 'started' ? s.origin.key : undefined);
}

/** What Sessions keeps to list every headless run of a session under it (boardLists.ts
 *  `placeHelpers`'s `shown`), beside the session's own key for its helpers: a judge's runs come
 *  by the hundred, so listing its helpers doesn't list them too. */
export function runsShownKey(parent: string): string {
  return `runs:${parent}`;
}

/** What Sessions keeps to list every side conversation of a session under it, answered ones too
 *  (`sidesListed`), beside its key for its helpers and its `runsShownKey`. */
export function sidesShownKey(parent: string): string {
  return `sides:${parent}`;
}

/** What Sessions keeps to list a helper or a run on its own that nothing on the board lists it
 *  under (a review of a PR), once a window asked to show it (boardLists.ts `revealing`), beside
 *  the keys that list a session's helpers, runs and side conversations. */
export function selfShownKey(key: string): string {
  return `self:${key}`;
}

/** What works for a session that Sessions can list in full under it: its helpers, the headless
 *  runs its commands started, its side conversations. */
export type KidKind = 'helpers' | 'runs' | 'sides';

/** What `shown` holds to list every one of `kind` under the session `key`. */
export function shownKeyOf(kind: KidKind, key: string): string {
  return kind === 'helpers' ? key : kind === 'runs' ? runsShownKey(key) : sidesShownKey(key);
}

/** A way back from listing every one of a kind under a session (`shown`), at the end of what's
 *  listed under it: which kind, whose (`key`, `title`), and how many would leave the list, none
 *  only while a search is on (`foldsOf`). */
export interface Fold {
  kind: KidKind;
  key: string;
  title: string;
  hides: number;
  /** How many of the helpers it hides are snoozed (`helperAtWork`), and under a bot, how many are
   *  at work (`botHelperListed`); the rest finished. */
  snoozed?: number;
  working?: number;
  /** Its helpers are a bot's, which stay listed only while they want you. */
  bot?: boolean;
}

/** What the helpers a session lists only on asking are, of `hides`, `snoozed` of them snoozed and
 *  `working` of them at work (a bot's, `botHelperListed`): a menu's and a fold's word for them. */
export function helpersAwayWord(hides: number, snoozed: number, working = 0): string {
  const finished = hides - snoozed - working;
  const words = [working > 0 && 'working', snoozed > 0 && 'snoozed', finished > 0 && 'finished'].filter((w): w is string => !!w);
  if (words.length === 0) return 'finished';
  return words.length === 1 ? words[0] : `${words.slice(0, -1).join(', ')} and ${words[words.length - 1]}`;
}

/** Each one of a kind that works for a session, as its chip counts them (boardLists.ts
 *  `HelperCount`): where each stands. */
export interface KidCount {
  count: number;
  each: readonly { key?: string; status: Status; snoozedUntil?: number | null }[];
}

/** Whether a helper stays in sight under its session without asking for all of them (Sessions'
 *  rows, `placeHelpers`; its chip; the way back from listing them all; its row's menu): at work,
 *  waiting on you or with a turn to see, and not snoozed apart, which puts it away as a finished
 *  one is until its time (asked 2026-12-08). With `snoozeKeeps`, a snooze doesn't put it away:
 *  a bot's helper, which the bot lists as before (boardLists.ts `unlistedHelpers`), and one you
 *  pinned, which Pinned puts away itself (`asleepPins`). A helper's glance (`HelperGlance`) has
 *  its listed status already. */
export function helperAtWork(s: Pick<Session, 'status'> & Partial<Pick<Session, 'aside' | 'reading' | 'waitingHelpers' | 'snoozedUntil'>>, snoozeKeeps = false): boolean {
  return AGENT_BAY[listedStatus(s)] != null && (snoozeKeeps || !snoozedApart(s));
}

/** Whether a bot's helper stays in sight under it without asking for all of them: only while it
 *  wants you, asking you something, stopped with an error, or with a turn of its own to read,
 *  snoozed or not, as the bot listed it before. One at work, running or waiting on a command or
 *  its agents, rides on the bot's helpers chip, whose card lists each, and still counts for the
 *  bot's face and whether its row is listed (asked 2026-12-10: they took the room of what wants
 *  you). A helper's glance (`HelperGlance`) has its listed status already. */
export function botHelperListed(s: Pick<Session, 'status'> & Partial<Pick<Session, 'aside' | 'reading' | 'waitingHelpers' | 'snoozedUntil'>>): boolean {
  const status = listedStatus(s);
  return status === 'needs' || status === 'error' || status === 'unread';
}

/** Whether one of a kind stays listed under its session without asking for them all: a helper
 *  at work (`helperAtWork`), or under a bot (`bots`), one that wants you (`botHelperListed`); a
 *  run waiting on you (`unattended`); the side conversation answering (`sidesListed`). */
function staysListed(kind: KidKind, g: KidCount['each'][number], bots: boolean): boolean {
  return kind === 'helpers' ? (bots ? botHelperListed(g) : helperAtWork(g)) : kind === 'runs' ? g.status === 'needs' || g.status === 'error' : g.status === 'working';
}

/** Whether a helper is at rest, idle or stopped as Sessions lists it: one that Sessions lists
 *  nowhere is then left out of its bot's rows too, unless you asked to see all of its session's
 *  helpers (boardLists.ts `unlistedHelpers`). A helper's glance (`HelperGlance`) has its listed
 *  status already. */
export function atRest(s: Pick<Session, 'status'> & Partial<Pick<Session, 'aside' | 'reading' | 'waitingHelpers' | 'snoozedUntil'>>): boolean {
  const status = listedStatus(s);
  return status === 'idle' || status === 'stopped';
}

/** The folds for the sessions of one family Sessions lists (`members`: the session at its head,
 *  then the ones under it), each kind listed in full for one of them that has any, with how many
 *  of them would leave the list (`staysListed`); in a bot's family, the helpers of the bot and of
 *  its helpers stay only while they want you (`botHelperListed`), so ones at work leave too, and a
 *  session it started keeps its own as any session does. One that would take none away isn't
 *  offered (asked 2026-12-09): listing in full stays asked for, and its fold comes back once one
 *  of them would leave. While a search is on (`searching`) it's offered all the same: what a
 *  search lists isn't what `staysListed` says (boardLists.ts `placeHelpers`), and a helper at work
 *  the search didn't find leaves with it. The session the panel shows (`held`, by key) stays under
 *  a bot as one that wants you does (boardLists.ts `botFamilyListed`), so no fold counts it. */
export function foldsOf(members: readonly (Pick<Session, 'key' | 'title'> & Partial<Pick<Session, 'bot' | 'helper'>>)[], shown: ReadonlySet<string>, counts: Record<KidKind, (key: string) => KidCount | undefined>, searching = false, held: string | null = null): Fold[] {
  if (shown.size === 0) return [];
  const bot = !!members[0]?.bot?.current;
  // In a bot's family, a helper with a row listed under it stays for that row (boardLists.ts
  // `botFamilyListed`), whatever its own fold: what's under it doesn't go by that. So does the one
  // the panel shows, unless a search is on, which lists only what it found, or it's at rest, which
  // its bot's rows no longer have to keep once its helpers aren't all listed (`atRest`).
  const holds = bot ? holdersOf(members) : NO_KEYS;
  const keeps = (g: KidCount['each'][number]) => holds.has(g.key ?? '') || (!searching && g.key === held && !atRest(g));
  const out: Fold[] = [];
  members.forEach((m, i) => {
    const bots = bot && (i === 0 || helpsAnAgent({ helper: m.helper ?? null }));
    for (const kind of ['helpers', 'runs', 'sides'] as const) {
      const c = counts[kind](m.key);
      if (!c || c.count === 0 || !shown.has(shownKeyOf(kind, m.key))) continue;
      const away = c.each.filter((g) => !staysListed(kind, g, bots) && !(kind === 'helpers' && bots && keeps(g)));
      if (away.length === 0 && !searching) continue;
      out.push({ kind, key: m.key, title: m.title, hides: away.length, ...(kind === 'helpers' && { ...awayCounts(away, bots), ...(bots && { bot: true }) }) });
    }
  });
  return out;
}

/** The helpers among a family's rows (`members`) that have one listed under them, by key. */
function holdersOf(members: readonly (Pick<Session, 'key'> & Partial<Pick<Session, 'helper'>>)[]): Set<string> {
  const byKey = new Map(members.map((m) => [m.key, m]));
  const out = new Set<string>();
  for (const m of members) {
    for (let up = m.helper?.parent; up && byKey.has(up) && !out.has(up); up = byKey.get(up)?.helper?.parent) out.add(up);
  }
  return out;
}
const NO_KEYS: ReadonlySet<string> = new Set();

/** Of the helpers that leave the list (`away`), how many are snoozed and, under a bot (`bots`),
 *  how many are at work, as a fold or a menu says them (`helpersAwayWord`). Under a bot a snoozed
 *  one is counted by where it stands, as the bot lists it. */
export function awayCounts(away: readonly KidCount['each'][number][], bots: boolean): { snoozed: number; working: number } {
  if (!bots) return { snoozed: away.filter(snoozedApart).length, working: 0 };
  return { snoozed: 0, working: away.filter((g) => listedStatus(g) === 'working').length };
}

/** The side conversations Sessions lists under a session (`key`): the one answering, as a helper
 *  at work is, or every one where you asked (`sidesShownKey` in `shown`, its chip's double-click),
 *  the latest started first. They're questions about the session, not sessions: a row's click
 *  shows its conversation above the session's box. */
export function sidesListed(list: readonly SideGlance[] | undefined, key: string, shown: ReadonlySet<string>): readonly SideGlance[] {
  if (!list || list.length === 0) return NO_SIDES;
  return shown.has(sidesShownKey(key)) ? list : list.filter((g) => g.running);
}
/** Whether a session's work is finished (`Session.finished`) and its turn is still over (not
 *  sent a prompt since, which puts it in Working ahead of the engine). */
export function isFinished(s: Pick<Session, 'status' | 'finished'>): boolean {
  return !!s.finished && (s.status === 'unread' || s.status === 'idle' || s.status === 'stopped');
}
/** Your turn only to be read: its turn ended, you haven't seen it, and its work is finished
 *  (`Session.finished`). It comes after the turns that want something of you wherever Your turn
 *  is listed or worked through. The engine's `Session::waits_finished` says the same. */
export function waitsFinished(s: Pick<Session, 'status' | 'finished'>): boolean {
  return s.status === 'unread' && !!s.finished;
}

/** Two sessions, the finished turns that are only yours to read after the others. */
const finishedLast = (a: Session, b: Session) => Number(waitsFinished(a)) - Number(waitsFinished(b));

const NO_SIDES: readonly SideGlance[] = [];

/** What a fold says: what leaves the list, and whose when it isn't the family's head. */
export function foldWords(f: Fold, head: boolean): string {
  const many = (n: number, one: string) => `${n} ${one}${n === 1 ? '' : 's'}`;
  const what =
    f.kind === 'helpers'
      ? f.hides > 0
        ? `Hide ${many(f.hides, `${helpersAwayWord(f.hides, f.snoozed ?? 0, f.working ?? 0)} helper`)}`
        : f.bot
          ? 'List only the helpers waiting on you'
          : 'List only the helpers at work'
      : f.kind === 'runs'
        ? f.hides > 0
          ? `Hide ${many(f.hides, 'headless run')}`
          : 'List none of the headless runs'
        : f.hides > 0
          ? `Hide ${many(f.hides, 'answered side conversation')}`
          : 'List only the side conversation answering';
  return head ? what : `${what} of ${f.title}`;
}

/** What a side conversation is called in a list: what it was first asked. */
export function sideTitle(g: Pick<SideGlance, 'question'>): string {
  return g.question || 'A side conversation';
}

/** Where a side conversation stands, as its glyph draws it (glyphs.tsx `SideGlyph`): answering, with
 *  an answer you haven't seen, or answered and seen. */
export type SideStatus = Extract<Status, 'working' | 'unread' | 'idle'>;
export function sideStatus(g: Pick<SideGlance, 'running' | 'answeredAt'>): SideStatus {
  return g.running ? 'working' : g.answeredAt != null ? 'unread' : 'idle';
}

/** Whether you've made it Quiet, or its bot, which is what you hear from: a bot's session is quiet
 *  besides after any turn of its that said nothing to you (the engine's bots/voice.rs). */
export function madeQuiet(s: Pick<Session, 'quiet' | 'bot'>): boolean {
  return s.bot?.current ? s.bot.heard === 'quiet' : !!s.quiet;
}

/** Whether a session can be made Loud, or be so no longer: not a helper, which goes by the session it
 *  works for, nor one a bot had before. Of a bot's session now, it's said of the bot (session.rs
 *  `loud`). */
export function canBeLoud(s: Session): boolean {
  return !s.archived && !helpsAnAgent(s) && (s.bot ? !!s.bot.current : !s.orchestrator);
}

/** Where what a session is ahead for comes: moved by you, having paged you, urgent, Loud, moved by
 *  an agent. */
const raiseRank = (r: Raised) => (r.kind && r.kind !== 'move' ? { paged: 1, urgent: 2, loud: 3 }[r.kind] : r.agent ? 4 : 0);

/**
 * The sessions ahead of the rest of what waits on you (`Session.raised`), in order: the ones you
 * moved to the top, then the ones that paged you, then the ones on urgent work, then the ones you
 * made Loud, then the ones agents moved up, so an agent's never goes over yours. Each is the latest
 * first but urgent and Loud ones, which are equal, so that they go by what they wait as and for how
 * long, as the rest do. Two that are none of these are equal too. As the engine has it (board.rs
 * `raised_order`).
 */
export function byRaise(a: Raised | undefined, b: Raised | undefined): number {
  if (a && b) return raiseRank(a) - raiseRank(b) || (a.kind === 'urgent' || a.kind === 'loud' ? 0 : b.at - a.at);
  return a ? -1 : b ? 1 : 0;
}

/**
 * Two sessions of one of the floating bar's groups, in its order (barfeed.rs): one moved to the
 * top first (`byRaise`), then the finished turns that are only yours to read after the others
 * (`waitsFinished`), then each is a queue, the longest first, so a new one joins the end, and
 * what waits on you is worked through first come, first served (queue.ts `byPlace`), or with
 * `newestFirst` (`[queue] newest_first`) the latest first. A status's time doesn't move while it
 * lasts, so rows hold their places.
 */
export function byStatusTime(a: Session, b: Session, newestFirst = false): number {
  return byRaise(a.raised, b.raised) || finishedLast(a, b) || (newestFirst ? statusAt(b) - statusAt(a) : statusAt(a) - statusAt(b));
}

/**
 * Most urgent first, the ones moved to the top first among their kind (`byRaise`), as the engine
 * sorts a lane's sessions; those that need you by how long they've waited, the rest by the one
 * you last sent a prompt, the finished turns that are only yours to read after the others
 * (`waitsFinished`). Activity would reorder working agents with every tool call; your prompts
 * only move one when you do something. The key settles a tie, as it does there.
 */
export function bySession(a: Session, b: Session): number {
  return (
    URGENCY[needsMidturn(a) ? 'needs' : a.status] - URGENCY[needsMidturn(b) ? 'needs' : b.status] ||
    byRaise(a.raised, b.raised) ||
    finishedLast(a, b) ||
    (waitingSince(a) ?? 0) - (waitingSince(b) ?? 0) ||
    b.lastPromptAt - a.lastPromptAt ||
    b.lastActivity - a.lastActivity ||
    (a.key < b.key ? -1 : a.key > b.key ? 1 : 0)
  );
}

/** When a session started, or when you last prompted it where its record doesn't say. */
export function startedOf(s: Session): number {
  return s.startedAt ?? s.lastPromptAt;
}

/** A finished turn waiting on you to read it: Your turn, or a reply that asks you something.
 *  Marking it seen makes it idle, which takes it off the bar and out of its bay. One that paged
 *  you while its turn goes on is seen too, which puts it back with what's working. */
export function seenable(s: Pick<Session, 'status' | 'asks' | 'cutOff' | 'paged'>): boolean {
  return pagedMidturn(s) || s.status === 'unread' || !!s.asks || (s.status === 'error' && s.cutOff != null);
}

/** Whether a session can be set aside for its side conversation (board.rs `apply_aside`): it needs
 *  you for something marking it seen doesn't settle (a call to allow, a question, a held message),
 *  and isn't set aside already. The engine holds it only while its side conversation answers. */
export function asideable(s: Pick<Session, 'status' | 'asks' | 'cutOff' | 'paged' | 'aside' | 'archived'>): boolean {
  return s.status === 'needs' && !seenable(s) && s.aside == null && !s.archived;
}

/** Whether a session can be marked unread: its turn is over and you've seen it (idle or
 *  stopped), and it isn't archived. It's Your turn again until it's seen or prompted (board.rs
 *  `apply_unread`). */
export function unreadable(s: Pick<Session, 'status' | 'asks' | 'archived'>): boolean {
  return !s.archived && !s.asks && (s.status === 'idle' || s.status === 'stopped');
}

/** Whether an archived session shows that as its status (ui/primitives.tsx `SessionGlyph`), where
 *  it's listed with the rest: on a PR, a todo, a link to it. Archiving ends nothing, so one at
 *  work, waiting on you or failing still shows that. */
export function archivedShows(s: Pick<Session, 'status'> & Partial<Pick<Session, 'archived'>>): boolean {
  return !!s.archived && (s.status === 'idle' || s.status === 'stopped' || s.status === 'unread');
}

/** Whether a session you've finished with is Done rather than Archived: marked done, with what
 *  was made for it still kept, within its days or while its worktree waits to go (the engine's
 *  board/done.rs `is_done`, which this mirrors). Its row in Done &
 *  Archived has a check for its box (ui/primitives `SessionGlyph`) and says how long it's kept
 *  (LaneRow.tsx `DoneChip`), and a search finds it with the section shut (boardLists.ts
 *  `archivedListed`). News on a PR of one that asks for work brings it back (board/prs.rs
 *  `done_primaries`). */
export function isDone(s: Pick<Session, 'done'> & Partial<Pick<Session, 'archived'>>, now: number): boolean {
  return !!s.archived && !!s.done && (!!s.done.waits || now < s.done.until);
}

/** Whether Codealong can close a session from its menu (idle.rs `close_one`): one running on
 *  this device in a terminal of its own, whose tab closes, or as a background job, which stops.
 *  The apps' sessions and the ones Codealong runs itself have no terminal to close. */
/** Whether Codealong can stop the turn a session is taking. A session Codealong runs on a Mac
 *  from before stops reached every harness says so by working alone. */
export function stoppable(s: Session): boolean {
  return !!s.stoppable || (!!s.hosted && s.status === 'working');
}

export const isOpenPr = (p: Pick<Pr, 'state'>): boolean => p.state !== 'merged' && p.state !== 'closed';

/** How `s` worked on `p`, as the PRs view links them (boardLists.ts `prRowOf`): by this Mac's
 *  records (`p.sessions`), or for a session on another of your Macs by that Mac's, which this one
 *  can't read (`elsewhere`, the devices view's `prSessions`). */
export function workedOn(p: PrItem, key: string, elsewhere?: PrSessionsElsewhere): PrSession | undefined {
  return p.sessions.find((x) => x.key === key) ?? elsewhere?.[p.key.toLowerCase()]?.find((x) => x.key === key);
}

/** The PRs a session worked on, newest activity first, as the PRs view links them (board.rs
 *  `pr_items`, and `elsewhere` for a session on another of your Macs); else its worktree's PR,
 *  when the session is on the worktree's branch. A PR associated only through a helper
 *  (`PrSession.viaHelper`) shows while open so long-lived bots don't pile up merged/closed PRs;
 *  open PRs come before ended ones. A PR the board doesn't list (one on a repo only another
 *  device reads, or that this Mac hasn't read since it opened) still comes from its worktree,
 *  beside the ones another Mac links. */
export function sessionPrs(prs: PrItem[], lane: Lane, s: Session, elsewhere?: PrSessionsElsewhere): Pr[] {
  const worked = prs.filter((p) => {
    const entry = workedOn(p, s.key, elsewhere);
    return !!entry && (!entry.viaHelper || isOpenPr(p));
  });
  const own = lane.pr && (s.branch ?? lane.branch) === lane.branch ? lane.pr : null;
  const linkedThere = worked.some((p) => !p.sessions.some((x) => x.key === s.key));
  const listed = (pr: Pr) => prs.some((p) => p.url.toLowerCase() === pr.url.toLowerCase());
  const all: Pr[] = own && (worked.length === 0 || (linkedThere && !listed(own))) ? [...worked, own] : worked;
  return [...all.filter(isOpenPr), ...all.filter((p) => !isOpenPr(p))];
}

/** The PRs a session directly worked on (excluding `viaHelper` links from its helpers), for
 *  work-status classification in Kanban (`sessionStage`) and Canvas (`actionOf`). */
export function sessionDirectPrs(prs: PrItem[], lane: Lane, s: Session): Pr[] {
  const worked = prs.filter((p) => p.sessions.some((x) => x.key === s.key && !x.viaHelper));
  if (worked.length > 0) return worked;
  return lane.pr && (s.branch ?? lane.branch) === lane.branch ? [lane.pr] : [];
}

/** The PRs a session's row in Sessions shows: its open PRs from the board (`openPrs`, including
 *  open PRs associated through its helpers), plus its worktree's PR (unless hidden under its
 *  worktree's heading, `inWorktree`, which already shows `lane.pr`). Deduplicated by URL. */
export function rowPrsOf(lane: Lane, openPrs?: readonly Pr[], inWorktree = false): Pr[] {
  const out: Pr[] = [];
  const seen = new Set<string>();
  const add = (p: Pr) => {
    if (seen.has(p.url)) return;
    seen.add(p.url);
    out.push(p);
  };
  if (openPrs) {
    for (const p of openPrs) {
      if (inWorktree && p.url === lane.pr?.url) continue;
      add(p);
    }
  }
  if (!inWorktree && lane.pr) add(lane.pr);
  return out;
}

export function closable(s: Session): boolean {
  return s.live && s.surface === 'cli' && !s.hosted && !shortOf(s.key) && (s.pid != null || s.attachCommand != null);
}

/** Whether it waits on you to answer a prompt, where what's typed would answer it (send.rs
 *  `waits_on_you`): not one whose reply only asks you something, nor one that's stuck, which sits
 *  at no prompt and takes a message as it would in its own terminal, nor one whose command waits
 *  for input in its terminal, where the answer is typed, nor one whose helper waits in its own. */
export function waitsOnYou(s: Pick<Session, 'status' | 'need' | 'stalledSince' | 'asks'>): boolean {
  const need = needOf(s);
  return s.status === 'needs' && need !== 'reply' && need !== 'stuck' && need !== 'input' && need !== 'start';
}

/** How a session's excerpt starts while a schedule of its waits for you to allow its shell commands
 *  (peer/types/src/model.rs `SCHEDULE_ASKS`). */
const SCHEDULE_ASKS = 'Run on a schedule · ';

/** Whether a schedule's shell commands are all it waits on you for (core's board.rs
 *  `only_schedule_asks` says the same): its turn is over, so what you write goes to it as any
 *  message does, and the ask stays until you answer it. */
export function onlyScheduleAsks(s: Session): boolean {
  return needOf(s) === 'approval' && !!s.excerpt?.startsWith(SCHEDULE_ASKS);
}

/** Why a session needs you (model.rs `Session::need`). What a session says of itself outright
 *  comes first, as it does there: quiet, it's stuck, and its turn ended on a reply that asks you
 *  something, that's what it waits on. What it holds its turn on (an approval, a question, a
 *  message) only the engine reads, and its word stands while the session needs you: a change
 *  made here ahead of the engine (ahead.ts) moves a session's status, and what it waited on goes
 *  with the status that said so. */
export function needOf(s: Pick<Session, 'status' | 'need' | 'stalledSince' | 'asks'>): Need | undefined {
  if (s.stalledSince != null) return 'stuck';
  if (s.status !== 'needs') return undefined;
  if (s.asks) return 'reply';
  return s.need === 'stuck' || s.need === 'reply' ? undefined : s.need;
}

/** Stuck in the middle of a turn (harness.rs `turn_running`), not on a command its turn left
 *  running in the background: a message waits for the step it's stuck on, as it does while it
 *  works. */
export function stuckMidTurn(s: Pick<Session, 'stalledSince' | 'background'>): boolean {
  return s.stalledSince != null && s.background == null;
}

/** Whether Mark as done ends it by its harness's own exit, typed into its terminal, which cleans
 *  up the worktree the harness made for it, rather than closing its tab: idle.rs
 *  `exits_its_own_way` says the same. Not while that exit would be taken for something else: a
 *  turn running, a command or agents left in the background, or a prompt waiting on you. */
export function exitsItsOwnWay(s: Session): boolean {
  return s.ownWorktree != null && s.harness === 'claude' && !s.ownWorktree.includes('/.codealong/worktrees/') && closable(s) && s.attachCommand == null && s.status !== 'working' && s.background == null && !s.agents?.length && !(s.status === 'needs' && !s.asks);
}

/** Whether the worktree made for `s` is one you reuse for new work, which stays however `s` ends:
 *  idle.rs `holds_a_reusable` says the same. Found by its path among `lanes`, on the device `s`
 *  is on, as `s` may be listed where it worked last. */
export function holdsReusable(lanes: readonly Lane[], s: Pick<Session, 'key' | 'ownWorktree'>): boolean {
  if (s.ownWorktree == null) return false;
  const device = shortOf(s.key);
  return lanes.some((l) => l.reuse != null && l.path === s.ownWorktree && (l.device?.short ?? null) === device);
}

/** A session and the worktree it's listed under as its own, not one it only visits. */
export interface Placed {
  lane: Lane;
  session: Session;
}

/** Where each session lives on the board: the lane it's listed under as its own. */
export function sessionHomes(lanes: Lane[]): Map<string, Placed> {
  const m = new Map<string, Placed>();
  for (const lane of lanes) for (const session of lane.sessions) if (!session.visitor && !m.has(session.key)) m.set(session.key, { lane, session });
  return m;
}

/** Where one session lives on the board (`sessionHomes` for one), or null once it's gone. */
export function homeOf(lanes: Lane[], key: string | null | undefined): Placed | null {
  if (!key) return null;
  for (const lane of lanes) {
    const session = lane.sessions.find((s) => s.key === key && !s.visitor);
    if (session) return { lane, session };
  }
  return null;
}

/** The session to open for something with several (a todo, a PR): the running one, else the one
 *  most recently active. */
export function liveOrLatest<T extends { session: Session }>(list: T[]): T | null {
  const better = (a: Session, b: Session) => (a.live !== b.live ? a.live : a.lastActivity > b.lastActivity);
  return list.reduce<T | null>((best, x) => (!best || better(x.session, best.session) ? x : best), null);
}

/** A worktree's branch as the lists and panels name it: the branch, or the commit a detached
 *  HEAD is at; null when git hasn't said either. */
export function branchLabel(lane: Pick<Lane, 'branch' | 'detached'>): string | null {
  return lane.branch ?? (lane.detached ? `detached @ ${lane.detached}` : null);
}

/** A worktree's name beside its repo: `main` for the repo's main worktree, as git calls it, else
 *  its callsign. Where the repo isn't beside it, the callsign (the repo's own name, for the main
 *  worktree) says more. */
export function worktreeName(lane: Pick<Lane, 'origin' | 'callsign'>): string {
  return lane.origin === 'main' ? 'main' : lane.callsign;
}

function prOpen(pr: Pick<Pr, 'state'>): boolean {
  return pr.state !== 'merged' && pr.state !== 'closed';
}

/** Whether an open PR needs work: failing checks or changes requested. The sidebar's PR needs
 *  work, for worktrees, sessions, PRs and todos alike. */
export function prNeedsWork(pr: Pick<Pr, 'state' | 'checks'> | null | undefined): boolean {
  return !!pr && prOpen(pr) && (pr.checks.failed > 0 || pr.state === 'changes');
}

/** The first rule that matches, as in the engine: agents that need you, work, finish, then the
 *  PR. A PR that needs work doesn't make the worktree need you; PR needs work finds it. */
export function bayOf(sessions: Session[], pr: Pr | null): [Bay, Status] {
  const has = (st: Status) => sessions.some((s) => s.status === st);
  if (has('needs') || sessions.some(needsMidturn)) return ['needs', 'needs'];
  if (has('error')) return ['needs', 'error'];
  if (has('working')) return ['working', 'working'];
  if (has('unread')) return ['unread', 'unread'];
  if (pr) return prOpen(pr) ? ['review', 'idle'] : ['merged', 'idle'];
  return ['idle', 'idle'];
}

/** A page takes precedence. A bot's questions take their place in the usual queue. */
function firstNeedingYou(ordered: Session[]) {
  return ordered.find(pagedMidturn) ?? ordered.find((s) => s.status === 'needs' || needsMidturn(s)) ?? ordered.find((s) => s.status === 'error');
}

/**
 * The sentence for a lane whose status changed under the filter. As in the engine (board.rs,
 * `headline`), an agent bay takes its sentence from the first agent with that status in the
 * lane's order, the one you last sent a prompt; the rest get a plain one.
 */
function headlineFor(bay: Bay, own: Session[], pr: Pr | null, since: string): [string, string | null] {
  // In the engine's order, whatever order they came in: a lane changed ahead of the engine
  // (ahead.ts) keeps its sessions where they were.
  const ordered = [...own].sort(bySession);
  const agent = bay === 'needs' ? firstNeedingYou(ordered) : bay === 'working' || bay === 'unread' ? ordered.find((s) => s.status === bay) : undefined;
  if (agent) return [agent.headline, agent.detail];
  if (pr && bay === 'merged') return [`#${pr.number} ${pr.state === 'closed' ? 'closed' : 'merged'}`, null];
  if (pr && bay === 'review') return [pr.checks.failed > 0 ? `#${pr.number} · checks failing` : `#${pr.number} ${pr.title}`, null];
  return [`No agents active ${since}`, null];
}

/** One helper as its session's row shows it: a status glyph on the chip, and a row on the chip's
 *  card (HelpersCard.tsx). Values, not the session, so the row draws again only when one of them
 *  changes (memoRow.ts). */
export interface HelperGlance {
  key: string;
  title: string;
  status: Status;
  /** Until when it's snoozed (`Session.snoozedUntil`), which puts it away (`helperAtWork`). */
  snoozedUntil?: number | null;
  /** What it left running in the background, which its glyph draws as waiting. */
  background?: string;
  /** When its status began. */
  since: number;
  /** The PR it reviews (`#204`), for an automatic review. */
  review: string | null;
  /** What it's doing, asking you, or last said (`Session.excerpt`). */
  excerpt: string | null;
  /** Who runs it, on which model when that's known. */
  account: string;
  model: string | null;
  /** Its worktree, where it isn't its session's. */
  worktree: string | null;
  /** Its session is told when its turn ends (`codealong start --helper --report`). */
  reports: boolean;
}

/** What a helper is called on its session's chip: an automatic review by the PR it reviews. */
export function helperName(g: Pick<HelperGlance, 'title' | 'review'>): string {
  return g.review ? `Review of ${g.review}` : g.title;
}

/** Where a helper stands, since when: `working for 3m`, `done 12m ago`. */
export function helperStands(g: Pick<HelperGlance, 'status' | 'since'>, now: number): string {
  return g.status === 'working'
    ? `working for ${duration(g.since, now)}`
    : g.status === 'needs'
      ? `waits on you, ${agoPhrase(g.since, now)}`
      : g.status === 'error'
        ? `stopped with an error ${agoPhrase(g.since, now)}`
        : `done ${agoPhrase(g.since, now)}`;
}

/** Where an unfinished helper stands, as its session's helpers chip says it, or what it left
 *  running (used by DoneHelpers.tsx and sessionDelete.ts). */
export function standsWords(h: Pick<Session, 'status' | 'statusSince' | 'lastActivity' | 'background' | 'agents'>, now: number): string {
  const since = h.statusSince ?? h.lastActivity;
  if (h.status === 'working' || h.status === 'needs' || h.status === 'error') return helperStands({ status: h.status, since }, now);
  return h.background != null ? 'left a command running in the background' : 'left agents running in the background';
}

/** A helper's line in its session's chip's tooltip, where the chip has no card: what it is, and
 *  where it stands since when. */
export function helperLine(g: Pick<HelperGlance, 'title' | 'review' | 'status' | 'since'>, now: number): string {
  return `${helperName(g)} · ${helperStands(g, now)}`;
}

/** Text in backticks, as the engine's `code` writes it: shown as code. */
function code(s: string): string {
  return `\`${s.replace(/`/g, "'")}\``;
}

function truncate(s: string, max: number): string {
  return [...s].length <= max ? s : `${[...s].slice(0, max - 1).join('').trimEnd()}…`;
}

/** How a session's excerpt starts while a command it runs waits for input (model.rs `TERMINAL_ASKS`). */
export const TERMINAL_ASKS = 'Waiting for input · ';

/** How a session's excerpt starts while a helper it started waits on you before it starts
 *  (model.rs `START_WAITS`). */
const START_WAITS = 'Its helper waits · ';

/** What a session set aside says before what it asked on the side (board.rs `ASKING_ON_THE_SIDE`). */
const ASKING_ON_THE_SIDE = 'Asking on the side · ';

/** A session's own sentence, as the engine words it (board.rs, `session_headline`). */
export function sessionHeadline(s: Session): [string, string | null] {
  const acct = code(s.account);
  const need = needOf(s);
  if (need === 'stuck') return [`${acct} is stuck · ${s.title}`, s.excerpt];
  // Set aside, it waits on its side conversation before it waits on you (board.rs `apply_aside`).
  if (setAside(s)) return [`${acct} waits on its side conversation · ${s.title}`, s.excerpt?.startsWith(ASKING_ON_THE_SIDE) ? s.excerpt.slice(ASKING_ON_THE_SIDE.length) : null];
  // What it's doing meanwhile is on its row; why it wants you is what a page is for.
  if (pagedMidturn(s)) return [`${acct} paged you · ${s.title}`, s.paged!.note ?? s.excerpt];
  if (needsMidturn(s)) return [`${acct} asks you · ${s.title}`, null];
  // Every headline names the session: its title after what it's doing.
  switch (s.status) {
    case 'needs':
      switch (need) {
        // A question, from its reply or held through the plugin, leaves the question itself below.
        case 'reply':
        case 'question':
          return [`${acct} asks you · ${s.title}`, s.excerpt?.startsWith('Asks you · ') ? s.excerpt.slice('Asks you · '.length) : null];
        // Another session's message it holds for you to allow (claude/held.rs): who it's from below.
        case 'message':
          return [`${acct} holds a message for you · ${s.title}`, s.excerpt?.slice('Held message '.length) ?? null];
        // A command it runs stopped at a question in its terminal: what it asks below.
        case 'input':
          return [`${acct}'s command asks you · ${s.title}`, s.excerpt?.startsWith(TERMINAL_ASKS) ? s.excerpt.slice(TERMINAL_ASKS.length) : null];
        // A helper it started waits in its terminal before it starts (starting.rs): what that shows below.
        case 'start':
          return [`${acct}'s helper waits on you · ${s.title}`, s.excerpt?.startsWith(START_WAITS) ? s.excerpt.slice(START_WAITS.length) : null];
        case 'approval':
          return [`${acct} ${s.harness === 'claude' ? 'is waiting for approval' : 'asks for approval'} · ${s.title}`, s.excerpt];
        default:
          return [`${acct} needs you · ${s.title}`, null];
      }
    case 'error':
      if (s.limit) return [`${acct} hit its usage limit · ${s.title}`, s.excerpt];
      if (s.cutOff != null) return [`${acct} was cut off · ${s.title}`, s.excerpt];
      return [`${acct} stopped with an error · ${s.title}`, s.excerpt];
    case 'working': {
      const since = workingSince(s);
      const detail = since != null ? (s.excerpt != null ? `{for:${since}} · ${s.excerpt}` : `{for:${since}}`) : s.excerpt;
      return [`${acct} · ${s.title}`, detail];
    }
    case 'unread':
      // Its glyph and bay already say it finished, so the title stands alone, as a working one's does.
      return [`${acct} · ${s.title}`, s.excerpt];
    case 'idle':
    case 'stopped':
      // What it last said, as a finished turn's row says (an orchestrator's, what its last run came
      // to): when it was is the row's own time, which "last turn 20m ago" only said again. While
      // active reporting helpers are running, say what it waits on instead of stale text.
      return [`${acct} · ${s.title}`, waitingOnHelpers(s) ? waitingHelpersWords(s.waitingHelpers!) : s.excerpt];
  }
}

/** The words of a meter's key: `session` is the 5-hour limit, `model:Opus` Opus's own week. */
export function limitName(meter: string | null): string {
  if (meter === 'session') return '5-hour limit';
  if (meter === 'week') return 'weekly limit';
  if (meter?.startsWith('model:')) return `weekly ${meter.slice('model:'.length)} limit`;
  return 'usage limit';
}

/** How long after a usage limit lifts Codealong waits before telling a stopped session to carry on,
 *  mirroring `reconnect::LIFTED_GRACE_MS` (3 minutes) so Claude Code's own auto-continue goes first. */
export const LIMIT_CARRY_ON_GRACE_MS = 3 * 60_000;

/** What a usage limit that stopped a session comes to, in a sentence or two: which limit, when it
 *  lifts and who carries it on then (`SessionLimit.continues`), and where it could go on (left out
 *  where a button beside it offers the move, and where its harness can't move a session to another
 *  account: `moves`, `MOVES_ACCOUNTS`). */
export function limitWords(account: string, limit: SessionLimit, now: number, offered = false, moves = true): string {
  const lifted = limit.resetsAt != null && limit.resetsAt <= now;
  const spent = limit.spendCapped ? ', with no extra usage to carry it' : '';
  const then = limit.continues ? ', and Codealong tells it to carry on then' : '';
  const carryAt = lifted && limit.continues && limit.resetsAt != null ? limit.resetsAt + LIMIT_CARRY_ON_GRACE_MS : null;
  const when = lifted
    ? carryAt != null && carryAt > now
      ? ` It has lifted since: Codealong carries it on ${resetsPhrase(carryAt, now)}.`
      : ' It has lifted since: send it something to go on.'
    : limit.resetsAt != null
      ? ` It lifts ${resetsPhrase(limit.resetsAt, now)}${then}.`
      : '';
  const where = lifted || offered || !moves ? '' : limit.moveTo ? ` ${limit.moveTo} has room: move it there to go on now.` : ' No other account has room.';
  return `It stopped at ${account}’s ${limitName(limit.meter)}${spent}.${when}${where}`;
}

/** What a usage limit that stopped a session comes to, in a few words for its banner: which limit,
 *  and when it lifts. `limitWords` says the rest, under the pointer. */
export function limitPhrase(limit: SessionLimit, now: number): string {
  const name = limitName(limit.meter);
  const said = `${name.charAt(0).toUpperCase()}${name.slice(1)}`;
  if (limit.resetsAt == null) return said;
  return limit.resetsAt <= now ? `${said} · lifted` : `${said} · lifts ${resetsPhrase(limit.resetsAt, now)}`;
}

/** Why a session's last turn ended, in a few words for its banner, where the session's glyph
 *  already says it ended badly: the whole sentence (`cutOffWords`, `apiErrorWords`,
 *  `signedOutWords`) is under the pointer. */
export function endedPhrase(s: Pick<Session, 'apiError'>, why: 'cut-off' | 'api' | 'signed-out'): string {
  if (why === 'cut-off') return 'Cut off partway';
  if (why === 'signed-out') return 'Signed out';
  const said = s.apiError?.said.trim().replace(/[\s.]+$/, '');
  return said ? `API error: ${said}` : 'Couldn’t reach its API';
}

/** Whether an API error ended a session's last turn and nothing has gone on since (`Session.apiError`,
 *  `connectionLost`, the only one a Mac from before 2026-11-11 sends). */
export function endedOnApiError(s: Pick<Session, 'apiError' | 'connectionLost' | 'status'>): boolean {
  return !!(s.apiError || s.connectionLost) && s.status !== 'working';
}

/** What an API error that ended a session's turn comes to, in its harness's words where it said
 *  them, and who carries it on: Codealong, once the API can be reached after a lost connection,
 *  else you (left out where a button beside it offers to try again). */
export function apiErrorWords(s: Pick<Session, 'apiError' | 'connectionLost'>, offered = false): string {
  const said = s.apiError?.said.trim().replace(/[\s.]+$/, '');
  const what = said ? `Its last turn ended on an API error: ${said}.` : 'Its last turn ended because it couldn’t reach its API: the machine slept, or the network dropped.';
  const then = s.connectionLost?.continues ? ' Codealong tells it to carry on once the API can be reached again.' : offered ? '' : ' Send it something to try again.';
  return `${what}${then}`;
}

/** Whether its provider's safety filter ended a session's last turn and nothing has gone on since
 *  (`Session.blocked`). */
export function endedBlocked(s: Pick<Session, 'blocked' | 'status'>): boolean {
  return !!s.blocked && s.status !== 'working';
}

/** Whether its account's sign-in was turned down at the end of its last turn, and nothing has gone
 *  on since (`Session.signedOut`). */
export function endedSignedOut(s: Pick<Session, 'signedOut' | 'status'>): boolean {
  return !!s.signedOut && s.status !== 'working';
}

/** What a turn its account's sign-in was turned down for comes to, in its harness's words, and who
 *  carries it on: Codealong, once the account is signed in again, else you. `offered` leaves out
 *  the sign-in where a button beside it offers that. */
export function signedOutWords(s: Pick<Session, 'signedOut' | 'account' | 'key'>, offered = false): string {
  const said = s.signedOut?.said.trim().replace(/[\s.]+$/, '');
  const what = `Its last turn ended because ${s.account}’s sign-in was turned down${said ? `: ${said}` : ''}.`;
  // A session on another device (its key led by `@`, devices.ts `shortOf`) signs in there: this
  // Mac's usage bar signs in its own accounts.
  const where = s.key.startsWith('@') ? 'on the Mac it runs on' : 'from its chip in the usage bar';
  const then = s.signedOut?.continues
    ? ' Codealong tells it to carry on once the account is signed in again, which often comes right by itself in a minute or two.'
    : offered
      ? ' Once you’ve signed in, send it something to go on.'
      : ` Sign in to it ${where}, then send it something to go on.`;
  return `${what}${then}`;
}

/** What a cut-off turn comes to (`Session.cutOff`), and how it goes on (left out where a button
 *  beside it offers that). */
export function cutOffWords(offered = false): string {
  const then = offered ? '' : ' Resume it, or send it something, to carry on.';
  return `Its last turn was cut off partway: what ran it ended (its terminal closed, Codealong or the machine restarted, or it was killed).${then}`;
}

/**
 * What a session waits on you for, as a label beside its title: the words its headline puts
 * before the title. A session's row leads with its title, and its glyph and bay already say it
 * needs you, so only the kind of need gets a label (none for a need with nothing more to say).
 */
export function sessionFlag(s: Session): InsightLabel | null {
  const need = needOf(s);
  if (need === 'stuck') return { label: 'Stuck', tone: 'warn', title: 'It says it’s busy, but nothing has happened for a while. It may be waiting on something.' };
  if (s.limit && s.status !== 'working') return { label: 'Limit', tone: 'bad', title: limitWords(s.account, s.limit, Date.now(), false, true) };
  if (endedSignedOut(s)) return { label: 'Signed out', tone: 'bad', title: signedOutWords(s) };
  if (s.connectionLost && s.status !== 'working') return { label: 'Network error', tone: 'warn', title: apiErrorWords(s) };
  if (s.cutOff != null && s.status !== 'working') return { label: 'Cut off', tone: 'bad', title: cutOffWords() };
  // Its Flagged chip says it, and why (blockedReplies.ts `flaggedLabel`).
  if (endedBlocked(s)) return null;
  if (s.status === 'error') return { label: 'Error', tone: 'bad', title: s.apiError ? apiErrorWords(s) : 'It stopped with an error.' };
  // A turn that ended on one reads as finished (Claude Code's), so the list says what ended it.
  if (s.apiError && s.status !== 'working') return { label: 'API error', tone: 'warn', title: apiErrorWords(s) };
  if (setAside(s)) return { label: 'On the side', tone: 'info', title: 'You set it aside until its side conversation answers. It needs you again then.' };
  if (s.status !== 'needs') return null;
  switch (need) {
    case 'reply':
      return { label: 'Asks you', tone: 'warn', title: 'Its last reply asks you something.' };
    case 'question':
      return { label: 'Asks you', tone: 'warn', title: 'It’s waiting for your answer to its question.' };
    case 'message':
      return { label: 'Message', tone: 'warn', title: 'Another session sent it a message, which it holds until you deliver or deny it.' };
    case 'approval':
      return { label: 'Needs approval', tone: 'warn', title: 'It’s waiting for you to allow what it wants to run.' };
    case 'input':
      return { label: 'Needs input', tone: 'warn', title: 'A command it runs in its terminal waits for you to type something there.' };
    case 'start':
      return { label: 'Helper waits', tone: 'warn', title: 'A helper it started waits in its terminal on a screen of its own before it starts. Answer it from the helper’s line under its title, on the Mac it runs on.' };
    default:
      return null;
  }
}

/** An idle lane's sentence, as the engine words it: its latest own session, else the session that
 *  made it or worked in it, else what git says. */
function idleHeadline(lane: Lane, own: Session[]): [string, string | null] {
  const latest = latestOf(own);
  if (latest) return [sessionHeadline(latest)[0], `last turn {ago:${latest.lastActivity}}`];
  const guest = lane.sessions.find((s) => s.visitor && !s.archived);
  if (guest) return [`${guest.visitor === 'made this worktree' ? 'Made by' : 'Worked on by'} ${code(guest.account)} · ${guest.title}`, `last turn {ago:${guest.lastActivity}}`];
  const g = lane.git;
  if (g && g.dirty > 0) return ['Uncommitted changes', `${g.dirty} files`];
  if (g?.lastCommit) {
    const commit = truncate(g.lastCommit, 70).replace(/`/g, "'");
    return ['No agents', g.lastCommitAt != null ? `Last commit {ago:${g.lastCommitAt}} · ${commit}` : commit];
  }
  return ['No agents', null];
}

/** Whether a session counts toward its worktree's status, as board.rs has it: the worktree's own
 *  (not a visitor's), not archived, not a reusable worktree's earlier work, and not a helper or
 *  headless run that doesn't need you. The bays, the rows' lines, the status filters and their
 *  counts all go by it. */
function inStatus(s: Session): boolean {
  return !s.visitor && !s.archived && !s.earlier && !unattended(s);
}

/**
 * The lane with its sessions' statuses changed (src/ahead.ts): the bay, glyph and sentence
 * worked out again from its own sessions, as the engine would. A lane whose PR puts it in review
 * or merged keeps the engine's sentence when it was there already.
 */
export function relaned(lane: Lane, sessions: Session[]): Lane {
  const own = sessions.filter(inStatus).sort(bySession);
  const [bay, glyph] = bayOf(own, lane.pr);
  const next = { ...lane, sessions, bay, glyph };
  if (bay === 'needs' || bay === 'working' || bay === 'unread') {
    const first = bay === 'needs' ? firstNeedingYou(own) : own.find((s) => s.status === glyph);
    if (first) return { ...next, headline: first.headline, detail: first.detail };
  }
  if (bay === 'idle') {
    // From the sessions it's left with: a visitor that's gone no longer speaks for it.
    const [headline, detail] = idleHeadline(next, own);
    return { ...next, headline, detail };
  }
  if (bay === lane.bay) return next;
  const [headline, detail] = headlineFor(bay, own, lane.pr, '');
  return { ...next, headline, detail };
}

/**
 * The lane with only `sessions`, its status worked out again from its own current ones, as the
 * engine's is (archived ones and a reusable worktree's earlier work left out). An agent bay's
 * sentence is always worked out again: it's the first agent's of that status (board.rs
 * `headline`), and the one the engine named may be one the filter took out, with another of the
 * same status left. A PR's or an idle worktree's sentence stays the engine's while its bay does.
 */
function withSessions(lane: Lane, sessions: Session[], since: string): Lane {
  if (sessions.length === lane.sessions.length) return lane;
  const own = sessions.filter(inStatus);
  const [bay, glyph] = bayOf(own, lane.pr);
  const agents = bay === 'needs' || bay === 'working' || bay === 'unread';
  if (!agents && bay === lane.bay && glyph === lane.glyph) return { ...lane, sessions };
  const [headline, detail] = headlineFor(bay, own, lane.pr, since);
  return { ...lane, sessions, bay, glyph, headline, detail };
}

/** The copies of worktrees one of the lists makes, each with what it was made for. */
export type LaneCopies = WeakMap<Lane, { args: string; copy: Lane }>;

/**
 * The copy of `lane` that `make` made for `args` the last time it was asked, while `lane` is the
 * same object and `args` the same; else a new one, kept in `copies`. A push hands back every
 * worktree that didn't change as the same object (reuse.ts), so its copy stays the same too, and
 * its row skips rendering (memoRow.ts) where a fresh copy would render it again on every push.
 */
export function keptCopy(lane: Lane, copies: LaneCopies, args: string, make: () => Lane): Lane {
  const kept = copies.get(lane);
  if (kept && kept.args === args) return kept.copy;
  const copy = make();
  copies.set(lane, { args, copy });
  return copy;
}
const AGED: LaneCopies = new WeakMap();

/** The lane with only the sessions active since `cutoff`. */
export function ageFiltered(lane: Lane, cutoff: number, since: string): Lane {
  if (cutoff <= 0) return lane;
  return keptCopy(lane, AGED, `${cutoff} ${since}`, () =>
    withSessions(
      lane,
      lane.sessions.filter((s) => s.lastActivity >= cutoff),
      since,
    ),
  );
}

/**
 * Worktrees active since `cutoff`, and pinned ones however long they've been quiet, each
 * showing only its sessions active since then. Pinned sessions don't count here: they belong
 * to the Sessions view. A cutoff of 0 filters nothing.
 */
export function filterByAge(lanes: Lane[], cutoff: number, pinnedLanes: Set<string>, since: string): Lane[] {
  if (cutoff <= 0) return lanes;
  return lanes.filter((l) => l.lastActivity >= cutoff || pinnedLanes.has(l.id)).map((l) => ageFiltered(l, cutoff, since));
}

/** The one most recently active. */
function latestOf(sessions: Session[]): Session | null {
  return sessions.reduce<Session | null>((a, s) => (a == null || s.lastActivity > a.lastActivity ? s : a), null);
}

/**
 * A worktree as the status filters show it, or null when they leave it out. In review and PR
 * needs work are about its PR and keep it whole. Needs you, Working and Your turn narrow it to
 * its agents in those states (`inStatus`: not archived ones), and it moves to the bay they put it
 * in, as it does under the age filter. No filter keeps every worktree.
 */
export function narrowed(lane: Lane, fs: readonly Filter[], since: string): Lane | null {
  if (fs.length === 0) return lane;
  const forPr = fs.some((f) => (f === 'work' ? prNeedsWork(lane.pr) : !AGENT_FILTERS.has(f) && lane.bay === f));
  if (forPr) return lane;
  const sessions = lane.sessions.filter((s) => inStatus(s) && fs.includes(AGENT_BAY[listedStatus(s)] as Filter));
  if (sessions.length === 0) return null;
  // The same copy while the worktree and the filters stay the same, so its row skips rendering
  // between pushes, as `ageFiltered`'s does (`keptCopy`).
  return keptCopy(lane, NARROWED, `${[...fs].sort().join(',')} ${since}`, () => {
    // It shows in its agents' bay even when its other agents put it elsewhere: one working and
    // one finished shows under Your turn when that's what you picked.
    const [bay, glyph] = bayOf(sessions, lane.pr);
    const [headline, detail] = headlineFor(bay, sessions, lane.pr, since);
    return { ...lane, sessions, bay, glyph, headline, detail };
  });
}
const NARROWED: LaneCopies = new WeakMap();

/** The statuses that are about agents, not a worktree's PR. */
const AGENT_FILTERS = new Set<Filter>(['needs', 'working', 'unread']);

/**
 * The status filters' counts: agents that need you, are working or just finished (`inStatus`), and
 * worktrees whose PR is in review or needs work.
 */
export function inboxCounts(lanes: Lane[]): { needs: number; working: number; unread: number; review: number; work: number } {
  const c = { needs: 0, working: 0, unread: 0, review: 0, work: 0 };
  for (const lane of lanes) {
    // As the list has them: one set aside for its side conversation is with what works.
    for (const s of lane.sessions.filter(inStatus)) {
      const bay = AGENT_BAY[listedStatus(s)];
      if (bay === 'needs' || bay === 'working' || bay === 'unread') c[bay]++;
    }
    if (lane.bay === 'review') c.review++;
    if (prNeedsWork(lane.pr)) c.work++;
  }
  return c;
}

/**
 * A session's sentence without the account it starts with, which the chip beside it shows:
 * "`claude` asks you · Fix the test" reads "asks you · Fix the test".
 */
export function withoutAccount(headline: string): string {
  return headline.replace(/^`[^`]*`\s*(?:·\s*)?/, '');
}

/** What a session is doing or said last, for a row under its title. Its time is in the row's
 *  own column, so the detail's running time is left out. */
export function sessionWhy(detail: string | null, headline: string, now: number): string {
  const text = detail ? detail.replace(/^\{for:-?\d+\}( · )?/, '') : withoutAccount(headline);
  return withTimes(text.replace(/`/g, ''), now);
}

/** Working only in that it waits on what its turn left running in the background (a CI watch, a
 *  build, its agents), or on a command you ran for it, which wakes it when it ends: counted as
 *  working, drawn with a clock rather than a spinner. The engine's `Session::waits_in_background`
 *  says the same. */
/** Whether a session's work isn't over: it's taking a turn or has what its turn left running in
 *  the background, a command you ran for it still runs (an app's thread between turns has one
 *  without running itself), or it waits on you (a call to allow, a question, a reply that asks,
 *  an error).
 *  Mark as done on the session a helper works for asks what becomes of one like this (menus.ts
 *  `doneHelpers`). The engine's `Session::unfinished` says the same. */
export function unfinished(s: Pick<Session, 'live' | 'status' | 'background' | 'agents' | 'running'>): boolean {
  const atWork = s.status === 'working' || s.background != null || (s.agents?.length ?? 0) > 0 || s.running?.yours === true;
  return (s.live && atWork) || s.running?.yours === true || s.status === 'needs' || s.status === 'error';
}

export function waitsInBackground(s: Pick<Session, 'status' | 'background' | 'agents' | 'running'>): boolean {
  return s.status === 'working' && (s.background != null || (s.agents?.length ?? 0) > 0 || s.running?.yours === true);
}

/** A worktree that's working only through sessions that wait on their background commands. */
export function laneWaits(lane: Pick<Lane, 'glyph' | 'sessions'>): boolean {
  const working = lane.sessions.filter((s) => s.status === 'working');
  return lane.glyph === 'working' && working.length > 0 && working.every(waitsInBackground);
}
