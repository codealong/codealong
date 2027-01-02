// Bots in the windows (the engine's bots/): an agent Codealong keeps going under a name of its own
// (`bot:security`), one session at a time, with a standing prompt, notes it keeps between its
// sessions, and the schedules that wake it. The sidebar lists every bot (SideBots.tsx), and its
// session leads Sessions under Bots, the orchestrators with it (`botRows`), only the active
// ones unless you ask for all (`botsListedRows`); a bot with no session is listed by a stand-in (`standIn`),
// a session that isn't one, keyed `bot:<id>`, whose panel is the bot's own (BotPanel.tsx) and
// which nothing sends a session's request for (`isStandIn`). Its earlier sessions are archived,
// listed only under it; its helpers go under its session, whatever they wait on, and with Started
// sessions under their session, the sessions it started (boardLists.ts `botTops`). Bots go in your
// order, dragged or moved with ⌃⌘↑ ⌃⌘↓ (`useBotOrder`), and by name where you haven't. What's done
// to a bot is a `botOp`.

import { useCallback, useMemo } from 'react';
import { botOp } from './api';
import type { MenuAction, MenuGroup, MenuSpec } from './contextMenu';
import { resetsPhrase } from './format';
import { reorderGroup } from './groups';
import { helpsAnAgent, listedStatus, listedUnder, sessionPrs } from './lanes';
import { desktopItem, sections } from './menus/shared';
import { errorText, type Report } from './report';
import type { Bot, BotItem, BotOp, DesktopPinned, Lane, Pr, PrItem, RoutingGroup, Schedule, ScheduleItem, SchedulePastSession, Session, SessionBot, StartPlace, Status, UnreadSchedule } from './types';
import type { PrSessionsElsewhere } from './boardLists';
import type { SessionItem } from './ui/SessionsView';
import { ALL_PROJECTS } from './quick';
import { flag, oneOf, strings, useStored } from './stored';

/** What a bot is named by, and a stand-in's key begins with. */
export const BOT_PREFIX = 'bot:';

/** A bot's name as a command takes it: `bot:security`. */
export function botHandle(bot: Pick<BotItem, 'slug'>): string {
  return `${BOT_PREFIX}${bot.slug}`;
}

/** A bot's name: its own, which its session's title may not be. */
export function botName(s: Pick<Session, 'bot' | 'title'> | undefined): string {
  return s?.bot?.name ?? s?.title ?? '';
}

/** Whether a session is a bot's stand-in (`standIn`), not a session: nothing it lists is asked of
 *  the engine as a session's. */
export function isStandIn(s: { key: string } | null | undefined): boolean {
  return !!s && s.key.startsWith(BOT_PREFIX);
}

/** The bot a stand-in stands for, by its key. */
export function botOfStandIn(bots: readonly BotItem[] | undefined, key: string): BotItem | undefined {
  return key.startsWith(BOT_PREFIX) ? bots?.find((b) => b.id === key.slice(BOT_PREFIX.length)) : undefined;
}

/** What a bot is on the desktop (desktop.rs `Kind::Bot`): its face, by its id, whichever of its
 *  sessions it's on. Only this Mac's: another Mac's bots aren't on the board its card reads. */
export function botPin(bot: Pick<SessionBot, 'id'> | null | undefined): DesktopPinned | null {
  return bot && !bot.id.startsWith('@') ? { ref: 'bot', key: bot.id } : null;
}

/** The bot whose session `s` is, now or before. */
export function botOf(bots: readonly BotItem[] | undefined, s: Pick<Session, 'key' | 'bot'>): BotItem | undefined {
  return isStandIn(s) ? botOfStandIn(bots, s.key) : s.bot ? bots?.find((b) => b.id === s.bot?.id) : undefined;
}

/** Open PRs whose direct worker is a non-review helper belonging to `bot` (attached to its
 *  stand-in `bot:<id>`, or started by its current/past sessions — including earlier sessions that
 *  `ArchivedIndex::extract` stripped from `lanes`), so a bot with no live session still shows its
 *  helpers' open PRs. */
export function standInBotPrs(prs: readonly PrItem[], lanes: readonly Lane[], bot: Pick<BotItem, 'id' | 'past' | 'session' | 'kept'>): PrItem[] {
  const botKeys = new Set<string>([`${BOT_PREFIX}${bot.id}`, ...bot.past.map((p) => p.key)]);
  if (bot.session) botKeys.add(bot.session);
  if (bot.kept) botKeys.add(bot.kept);
  const byKey = new Map<string, Session>();
  for (const lane of lanes) for (const s of lane.sessions) if (!s.visitor && !byKey.has(s.key)) byKey.set(s.key, s);
  const belongsToBot = (key: string): boolean => {
    let cur: string | undefined = key;
    const seen = new Set<string>();
    let hopped = false;
    while (cur && !seen.has(cur)) {
      seen.add(cur);
      const s = byKey.get(cur);
      if (!s) return hopped && botKeys.has(cur);
      if (hopped && (s.bot?.id === bot.id || botKeys.has(s.key))) return true;
      const parent = s.helper && !s.helper.pr ? s.helper.parent : null;
      if (!parent) return false;
      if (botKeys.has(parent)) return true;
      hopped = true;
      cur = parent;
    }
    return false;
  };
  return prs.filter((p) => p.state !== 'merged' && p.state !== 'closed' && p.sessions.some((x) => !x.viaHelper && belongsToBot(x.key)));
}

/** Open PRs indexed by session key (including PRs associated via helpers, and stand-in bots whose
 *  helpers have open PRs), for session list rows (`MainBoardList`). A session on another of your
 *  Macs has the PRs that Mac says it worked on (`elsewhere`, the devices view's `prSessions`), as
 *  the PRs view lists them. */
export function openPrsBySession(prs: readonly PrItem[], lanes: readonly Lane[], bots: readonly SessionItem[], botItems: readonly BotItem[] = [], elsewhere?: PrSessionsElsewhere): Map<string, Pr[]> {
  const byKey = new Map<string, Pr[]>();
  for (const pr of prs) {
    if (pr.state === 'merged' || pr.state === 'closed') continue;
    const there = elsewhere?.[pr.key.toLowerCase()] ?? [];
    for (const x of [...pr.sessions, ...there]) {
      let list = byKey.get(x.key);
      if (!list) byKey.set(x.key, (list = []));
      if (!list.includes(pr)) list.push(pr);
    }
  }
  for (const r of bots) {
    if (!isStandIn(r.session) || !r.session.bot) continue;
    const item = botItems.find((b) => b.id === r.session.bot?.id) ?? { id: r.session.bot.id, past: [], session: undefined };
    const found = standInBotPrs(prs, lanes, item);
    if (found.length > 0) byKey.set(r.session.key, found);
  }
  return byKey;
}

/** The PRs a session's (or stand-in bot's) header shows in its panel; `elsewhere` as
 *  `sessionPrs` has it. */
export function sessionPanelPrs(prs: PrItem[], lanes: readonly Lane[], lane: Lane, session: Session, bot?: BotItem, elsewhere?: PrSessionsElsewhere): Pr[] {
  return isStandIn(session) && bot ? standInBotPrs(prs, lanes, bot) : sessionPrs(prs, lane, session, elsewhere);
}

function sameProject(a: string | null | undefined, b: string | null | undefined): boolean {
  return (a ?? '').toLowerCase() === (b ?? '').toLowerCase();
}

/** The bots a view lists: under a project, those whose sessions start in it; under All projects,
 *  every one. In your order (`order`, their ids as you moved them, `useBotOrder`), and those it
 *  doesn't name after them, by name. */
export function botsIn(bots: readonly BotItem[] | undefined, current: string, order: readonly string[] = []): BotItem[] {
  const all = current === ALL_PROJECTS;
  const rank = new Map(order.map((id, i) => [id, i]));
  const at = (b: BotItem) => rank.get(b.id) ?? order.length;
  return (bots ?? []).filter((b) => all || sameProject(b.project, current)).sort((a, b) => at(a) - at(b) || a.name.localeCompare(b.name));
}

/** Where this window keeps your order of the bots: their ids. */
export const BOT_ORDER_KEY = 'codealong.botOrder';

/** Your order of the bots after one of their rows under Bots (`rows`, as `botRows` lists them)
 *  moved, by its session's key, to insertion point `index` among them: every bot (`bots`) in the
 *  order All projects lists them, the ones listed elsewhere (another project's) keeping their
 *  places. Null when nothing moves, or the key is no bot's row. */
export function botOrderAfter(order: readonly string[], bots: readonly BotItem[], rows: readonly SessionItem[], key: string, index: number): string[] | null {
  const shown = rows.flatMap((r) => (r.session.bot ? [r.session.bot.id] : []));
  const id = rows.find((r) => r.session.key === key)?.session.bot?.id;
  if (!id) return null;
  const listed = botsIn(bots, ALL_PROJECTS, order).map((b) => b.id);
  const next = reorderGroup(shown, listed, id, index);
  return next.every((x, i) => x === listed[i]) ? null : next;
}

/** Where this window keeps which bots Sessions lists in rows (`BotsShown`). */
export const BOTS_SHOWN_KEY = 'codealong.botsShown';
const BOTS_SHOWN_STORED = oneOf<BotsShown>(['active', 'all']);

/** How this window lists the bots: in your order (`botsIn`), and only the active ones' rows or
 *  every one's (`botsListedRows`). */
export interface BotListing {
  order: readonly string[];
  shown: BotsShown;
  showArchivedBots?: boolean;
}

/** Your order of the bots (`botsIn`) and moving one in it (`botOrderAfter`), and which of them
 *  Sessions lists in rows and changing that, as this window keeps them. */
export function useBotOrder(): BotListing & { order: string[]; move: (bots: readonly BotItem[], rows: readonly SessionItem[], key: string, index: number) => void; setShown: (next: BotsShown) => void; setShowArchivedBots: (on: boolean) => void } {
  const [order, setOrder] = useStored(BOT_ORDER_KEY, strings, [] as string[]);
  const [showArchivedBots, setShowArchivedBots] = useStored('codealong.showArchivedBots', flag, false);
  const [shown, setShown] = useStored<BotsShown>(BOTS_SHOWN_KEY, BOTS_SHOWN_STORED, 'active');
  const move = useCallback((bots: readonly BotItem[], rows: readonly SessionItem[], key: string, index: number) => setOrder((prev) => botOrderAfter(prev, bots, rows, key, index) ?? prev), [setOrder]);
  return useMemo(() => ({ order, move, shown, setShown, showArchivedBots, setShowArchivedBots }), [order, move, shown, setShown, showArchivedBots, setShowArchivedBots]);
}

/** Only a chat lane on the bot's own machine can stand in for a missing worktree. */
function botLane(b: BotItem, lanes: readonly Lane[]) {
  if (b.worktree) {
    const lane = lanes.find((l) => l.id === b.worktree);
    if (lane || b.archivedAt == null) return lane;
  }
  return lanes.find((l) => l.startsChats && (l.device ? b.id.startsWith(`@${l.device.short}:`) : !b.id.startsWith('@')));
}

/** A bot's rows in Sessions, under Bots: its session's, where the board lists it, else a stand-in
 *  in the worktree it starts in (or where Codealong's chats are, for one in no project). One whose
 *  worktree isn't on the board isn't listed. */
export function botRows(bots: readonly BotItem[], rows: readonly SessionItem[], lanes: readonly Lane[], now: number): SessionItem[] {
  const out: SessionItem[] = [];
  for (const b of bots) {
    if (b.archivedAt != null && !b.session) continue;
    const own = rows.find((r) => r.session.bot?.id === b.id && r.session.bot.current && !r.session.archived);
    if (own) {
      out.push(own);
      continue;
    }
    const lane = botLane(b, lanes);
    if (lane) out.push({ kind: 'agent', key: `${lane.id}::${BOT_PREFIX}${b.id}`, lane, session: standIn(b, lane, now) });
  }
  return out;
}

/** Archived bots have a row only, below the active bots. A search by name or handle finds
 *  them even when hidden. A turn still finishing stays in its usual place until then. */
export function archivedBotRows(bots: readonly BotItem[], lanes: readonly Lane[], now: number, show: boolean, query: string): SessionItem[] {
  const find = query.trim().toLowerCase();
  if (!show && !find) return [];
  const rows: SessionItem[] = [];
  for (const b of bots) {
    if (b.archivedAt == null || b.session) continue;
    if (find && !`${b.name} ${botHandle(b)}`.toLowerCase().includes(find)) continue;
    const lane = botLane(b, lanes);
    if (lane) rows.push({ kind: 'agent', key: `${lane.id}::${BOT_PREFIX}${b.id}`, lane, session: standIn(b, lane, now), archivedBot: b });
  }
  return rows;
}

/** Which bots Sessions lists in rows under Bots (BotRows.tsx): only the active ones
 *  (`botActive`), as it starts, or every one. Kept as your bots' order is (`useBotOrder`). */
export type BotsShown = 'active' | 'all';

/** What a bot's standing is read from: its session's, and its helpers'. */
type Standing = Pick<Session, 'status'> & Partial<Pick<Session, 'waitingHelpers' | 'snoozedUntil' | 'aside' | 'reading' | 'listening'>>;

/** Whether one stands at `status` as Sessions lists it (lanes.ts `listedStatus`: one set aside for
 *  its side conversation, or waiting on Jev's read of its reply, is with what's working), and isn't
 *  snoozed, which waits on nobody. */
const standsAt = (s: Standing, ...status: Status[]): boolean => s.snoozedUntil == null && status.includes(listedStatus(s));

export type BotBadge = Status | 'listening';

/** What a bot's row in the sidebar says (SideBots.tsx), and its face at its corner, the most urgent first, of where it and
 *  the helpers under it stand as Sessions lists them: that it needs you, when it or a helper asks
 *  you something or stopped with an error, or a reporting helper it waits on needs you
 *  (`waitingHelpers`); that it's your turn, when it or one of them has said something for you;
 *  that it listens, even between turns when its session goes idle (board::apply_listening);
 *  that it works, when it or a helper does or it waits on helpers at work; else its own status.
 *  A snoozed one waits on nobody. */
export function botBadge(s: Standing, helpers: readonly Standing[] = []): BotBadge {
  const all = [s, ...helpers];
  if (all.some((x) => standsAt(x, 'needs', 'error')) || (s.snoozedUntil == null && (s.waitingHelpers?.waiting ?? 0) > 0)) return 'needs';
  if (all.some((x) => standsAt(x, 'unread'))) return 'unread';
  if (s.listening) return 'listening';
  if (all.some((x) => listedStatus(x) === 'working')) return 'working';
  return s.status === 'stopped' ? 'stopped' : 'idle';
}

/** Whether a bot is active, and so listed in a row while only the active ones are: it needs you,
 *  it's your turn, it listens or it works (`botBadge`). */
export function botActive(s: Standing, helpers: readonly Standing[] = []): boolean {
  const b = botBadge(s, helpers);
  return b === 'needs' || b === 'unread' || b === 'listening' || b === 'working';
}

/** The bot rows that can hold nested helpers under Bots (`useBoardLists.ts` -> `botTops`):
 *  every bot's live current session AND every stand-in row (`bot:<id>`) for a bot with no live
 *  session yet, so quietly attached working helpers stay visible under their bot. */
export function botHeadsOf(rows: readonly SessionItem[]): SessionItem[] {
  return rows.filter((r) => Boolean(r.session.bot?.current) || isStandIn(r.session));
}

/** The rows that lead Sessions (orchestrators.ts `leadRows`) as they're listed: every bot's with
 *  `all`, and while a search is on (`searching`), which lists what it finds, a helper under an
 *  idle bot too; else the active ones' (`botActive`, by the helpers listed under each, `under`)
 *  and the one whose session the panel shows (`held`), so what's selected is always in the list;
 *  and an orchestrator's session, which is no bot's, either way. */
export function botsListedRows(rows: readonly SessionItem[], under: (key: string) => readonly SessionItem[] | undefined, shown: BotsShown, searching = false, held: string | null = null): SessionItem[] {
  if (shown === 'all' || searching) return [...rows];
  return rows.filter((r) => !r.session.bot || r.session.key === held || botActive(r.session, (under(r.session.key) ?? []).map((h) => h.session)));
}

/** The bots only the active ones' rows leave out (`botsListedRows`): the idle ones, and those with
 *  no session, which the link at the heading's right end shows or hides (BotRows.tsx). */
export function idleBots(rows: readonly SessionItem[], under: (key: string) => readonly SessionItem[] | undefined): SessionItem[] {
  const listed = new Set(botsListedRows(rows, under, 'active').map((r) => r.key));
  return rows.filter((r) => !listed.has(r.key));
}

/** The bots the sidebar lists (SideBots.tsx): every bot's row of those that lead Sessions
 *  (orchestrators.ts `leadRows`), each bot once, so one whose session keeps watch over this project
 *  from another is here too. */
export function botFaces(rows: readonly SessionItem[]): SessionItem[] {
  const seen = new Set<string>();
  return rows.filter((r) => {
    const id = r.session.bot?.id;
    if (!id || seen.has(id)) return false;
    seen.add(id);
    return true;
  });
}

/** The row in Sessions a bot is listed as (`botRows`), and the project that lists it: its live
 *  session's row when it has one, else its stand-in's in the worktree it starts in (or where
 *  Codealong's chats are, for one in no project). Null when its worktree isn't on the board. */
export function botRowTarget(b: BotItem, lanes: readonly Lane[]): { key: string; laneId: string; project: string } | null {
  for (const lane of lanes) {
    const own = lane.sessions.find((s) => !s.visitor && !s.archived && ((s.bot?.id === b.id && s.bot.current) || (!!b.session && s.key === b.session)));
    if (own) return { key: `${lane.id}::${own.key}`, laneId: lane.id, project: b.project ?? own.orchestrator?.project ?? ALL_PROJECTS };
  }
  const lane = botLane(b, lanes);
  if (!lane) return null;
  return { key: `${lane.id}::${BOT_PREFIX}${b.id}`, laneId: lane.id, project: b.project ?? ALL_PROJECTS };
}

/** Of the helpers Sessions lists nowhere (`unlisted`), which a bot's own helpers at work are among,
 *  those that may go under a bot's session: not one that works, at whatever remove, for a session
 *  Sessions lists (`listed`, the rest of it, boardLists.ts `botTops`). Those go as Sessions lists
 *  them, its filters and all, so the rows that go under a bot with that session hold the ones it
 *  lists already. */
export function unlistedUnderBots(unlisted: readonly SessionItem[], listed: readonly SessionItem[]): SessionItem[] {
  if (listed.length === 0) return [...unlisted];
  const isListed = new Set(listed.map((r) => r.session.key));
  const byKey = new Map(unlisted.map((r) => [r.session.key, r]));
  const forListed = (r: SessionItem): boolean => {
    const seen = new Set([r.session.key]);
    for (let at = r; ; ) {
      const up = listedUnder(at.session, true);
      if (!up || seen.has(up)) return false;
      if (isListed.has(up)) return true;
      const next = byKey.get(up);
      if (!next) return false;
      seen.add(up);
      at = next;
    }
  };
  return unlisted.filter((r) => !forListed(r));
}

/** What a bot with no session is listed as: a session that isn't one, named for it, drawn as one
 *  that isn't running (its glyph a dashed ring), saying what wakes it next. */
export function standIn(b: BotItem, lane: Lane, now: number): Session {
  const at = b.since ?? b.updatedAt;
  return {
    key: `${BOT_PREFIX}${b.id}`,
    id: b.id,
    shortId: b.id.slice(0, 7),
    harness: 'claude',
    account: b.account || 'Auto',
    surface: 'cli',
    status: 'stopped',
    live: false,
    pid: null,
    title: b.name,
    cwd: lane.path,
    name: b.name,
    startedAt: null,
    statusSince: at,
    lastActivity: at,
    lastPromptAt: at,
    excerpt: noSessionWords(b, now),
    resumeCommand: null,
    appAccount: false,
    openTarget: '',
    visitor: null,
    headline: noSessionWords(b, now),
    detail: noSessionWords(b, now),
    branch: null,
    archived: false,
    attachCommand: null,
    stalledSince: null,
    emblem: b.face ?? undefined,
    bot: { id: b.id, slug: b.slug, name: b.name, emoji: b.emoji, n: b.n, current: false, paused: b.paused },
  } as Session;
}

const messagesWait = (n: number) => `${n} ${n === 1 ? 'message waits' : 'messages wait'}`;

/** What pausing a bot does, said wherever one is or can be (model bots.rs `Bot::paused`). */
export const PAUSED_MEANS = 'Only what you write wakes it. Its schedules are skipped, and what others send it waits until it’s resumed.';

/** What a paused bot's session says under its name. */
export function pausedWords(b: Pick<BotItem, 'waiting'>): string {
  return b.waiting > 0 ? `Paused · ${messagesWait(b.waiting)}` : 'Paused';
}

/** What a bot with no session says on its row: what wakes it next. */
export function noSessionWords(b: Pick<BotItem, 'archivedAt' | 'paused' | 'nextAt' | 'starting' | 'waiting' | 'triggers'>, now: number): string {
  if (b.archivedAt != null) return 'Archived';
  if (b.starting) return 'Its session is starting';
  if (b.paused) return b.waiting > 0 ? `Paused · ${messagesWait(b.waiting)}` : 'Paused · writing to it starts a session';
  if (b.waiting > 0) return `No session · ${messagesWait(b.waiting)}`;
  if (b.nextAt != null) return `No session · wakes ${resetsPhrase(b.nextAt, now)}`;
  return b.triggers.length > 0 ? 'No session · wakes when its schedules say' : 'No session · writing to it starts one';
}

/** What wakes a bot with no session next, in a sentence, under its panel's empty conversation. */
export function wakeWords(b: Pick<BotItem, 'paused' | 'nextAt' | 'waiting' | 'triggers'>, now: number): string {
  if (b.paused) return b.waiting > 0 ? `${messagesWait(b.waiting)} until it’s resumed.` : 'It’s paused: only what you write wakes it.';
  if (b.waiting > 0) return `${messagesWait(b.waiting)} for it.`;
  if (b.nextAt != null) return `Its schedules wake it ${resetsPhrase(b.nextAt, now)}.`;
  return b.triggers.length > 0 ? 'Its schedules wake it when they say.' : 'Nothing wakes it yet: a schedule can (Wakes a bot).';
}

/** Why one of a bot's sessions was taken over from, in a few words. */
export function endedWords(p: Pick<SchedulePastSession, 'ended' | 'full'>): string {
  switch (p.ended) {
    case 'stale':
      return p.full ? 'grew past the context cap' : 'gone on long enough';
    case 'fresh':
      return 'started afresh';
    case 'done':
      return 'marked done';
    case 'gone':
      return 'left the board';
  }
}

/** Which of a bot's earlier sessions started a helper of its, by number: a helper an earlier one
 *  started works for the bot's session now (bots.rs), which says so on its row. */
export function earlierSession(bots: readonly BotItem[] | undefined, s: Pick<Session, 'origin'>): { bot: BotItem; n: number } | null {
  const from = s.origin?.how === 'started' ? s.origin.key : null;
  if (!from) return null;
  for (const bot of bots ?? []) {
    const past = bot.past.find((p) => p.key === from);
    if (past) return { bot, n: past.n };
  }
  return null;
}

/** The schedules that wake a bot, as the Schedules view has them. */
export function triggersOf(b: Pick<BotItem, 'triggers'>, schedules: readonly ScheduleItem[] | undefined): ScheduleItem[] {
  return b.triggers.map((id) => schedules?.find((s) => s.id === id)).filter((s): s is ScheduleItem => !!s);
}

/** Where a bot's sessions run, as its settings and its box offer it: out of sight (as a helper's)
 *  unless one's picked. */
export const BOT_PLACES: { id: StartPlace | ''; label: string }[] = [
  { id: '', label: 'Out of sight' },
  { id: 'background', label: 'Background' },
  { id: 'terminal', label: 'Terminal' },
  { id: 'codealong', label: 'In Codealong' },
];

/** A bot as it's saved, from what the windows have of it. */
export function botOfItem(b: BotItem): Bot {
  const { id, slug, name, emoji, drawn, prompt, takes, folder, account, model, effort, place, freshAfter, helperDevice, heard, paused, may, asksFirst, team, draftsReplies, shared, own, createdAt, updatedAt, createdBy } = b;
  return { id, slug, name, emoji, drawn, prompt, takes: takes || undefined, folder, account, model, effort, place, freshAfter, helperDevice, heard, paused, may, asksFirst, team, draftsReplies, shared, own, createdAt, updatedAt, createdBy };
}

/** Whether Bot settings on `b` hold something Save would change (BotDialog.tsx): its settings, but
 *  an emoji picked for it as they opened (`autoEmoji`), which isn't yours; what it keeps watch
 *  over (`watch`, held apart from its settings); or a picture drawn and picked there (`picture`). */
export function botUnsaved(b: BotItem, draft: Bot, also: { autoEmoji: boolean; watch: boolean; picture: boolean }): boolean {
  const was = botOfItem(b);
  const settings = JSON.stringify({ ...draft, emoji: also.autoEmoji ? was.emoji : draft.emoji }) !== JSON.stringify(was);
  return settings || also.watch || (draft.drawn != null && also.picture);
}

/** A bot as it's saved from its box (BotFace.tsx `BotBox`): as the board has it, with what was
 *  picked there since (`picked`, which the board may not show yet) and the pick made now, so two
 *  picks made before the board shows the first both stay. */
export function botPicked(b: BotItem, picked: Partial<Bot>, change: Partial<Bot>): Bot {
  return { ...botOfItem(b), ...picked, ...change };
}

/** What was picked in a bot's box that the board may not show yet: the picks, how many saves of
 *  them are under way, and when the last one done was saved (the engine stamps `updatedAt`). */
export type BoxPicks = { change: Partial<Bot>; saving: number; savedAt: number };
export const NO_PICKS: BoxPicks = { change: {}, saving: 0, savedAt: 0 };

/** The picks to show over the board's bot: none once every save of them is done and the board
 *  shows the last or something later (a change in its settings, say), which then has the word,
 *  so a pick never stands over what was saved after it. */
export function picksShown(p: BoxPicks, b: Pick<BotItem, 'updatedAt'>): Partial<Bot> {
  return p.saving === 0 && b.updatedAt >= p.savedAt ? {} : p.change;
}

/** A pick made, its save under way. */
export function picksMade(p: BoxPicks, b: Pick<BotItem, 'updatedAt'>, change: Partial<Bot>): BoxPicks {
  return { ...p, change: { ...picksShown(p, b), ...change }, saving: p.saving + 1 };
}

/** A save done, at the time it was stamped with; or failed (`at` null), which drops the picks:
 *  the board's bot is what holds then. */
export function picksSaved(p: BoxPicks, at: number | null): BoxPicks {
  const saving = Math.max(0, p.saving - 1);
  return at == null ? { change: {}, saving, savedAt: p.savedAt } : { ...p, saving, savedAt: Math.max(p.savedAt, at) };
}

/** An account picked in a bot's box, with the place its sessions run in: the one it has while
 *  the account can start sessions there, or out of sight (null) when it can't (`botPlaces`). */
export function placeFor(account: string, place: StartPlace | null, accounts: readonly PlacesOf[], routing: Routing = NO_ROUTING): StartPlace | null {
  return place && botPlaces({ account, place: null }, accounts, routing).some((p) => p.id === place) ? place : null;
}

/** Changes a bot's settings from its box: where its sessions run and on what, saying so. What
 *  it comes to is when the save was stamped, or null when it failed (and said why). */
export function setBot(bot: Bot, said: string, report: Report): Promise<number | null> {
  return botOp({ op: 'save', bot }).then(
    (r) => {
      report.info(said);
      return r && 'updatedAt' in r ? r.updatedAt : bot.updatedAt;
    },
    (e: unknown) => {
      report.error(errorText(e));
      return null;
    },
  );
}

/** An account as a bot's place menu reads it: its name and where it starts sessions. */
type PlacesOf = { name: string; places: { place: StartPlace; label: string }[] };

/** This Mac's routing groups, and the one Auto goes through (`[routing] auto`, empty for none). */
export type Routing = { groups: readonly RoutingGroup[]; auto: string };
const NO_ROUTING: Routing = { groups: [], auto: '' };

/** The accounts a bot's sessions may start on, as a start picks one (start/groups.rs `resolve_group`):
 *  its account; a routing group's members, or every account for a group that names none; on
 *  Auto (''), those of the group Auto goes through, or every account. */
function botAccounts(account: string, accounts: readonly PlacesOf[], routing: Routing): readonly PlacesOf[] {
  const own = accounts.find((a) => a.name === account);
  if (own) return [own];
  const group = routing.groups.find((g) => g.name === (account || routing.auto));
  const names = group?.members.map((m) => m.account.trim()) ?? [];
  return names.length === 0 ? accounts : accounts.filter((a) => names.includes(a.name));
}

/** The places a bot's sessions may run in, as its box offers them: out of sight (none picked),
 *  then where its account starts sessions, or for Auto or a routing group, any of the accounts it
 *  starts on (each start picks one that can, `botAccounts`); with the place it has, named as its
 *  account names it, kept where it isn't among them. */
export function botPlaces(b: Pick<BotItem, 'account' | 'place'>, accounts: readonly PlacesOf[], routing: Routing = NO_ROUTING): { id: StartPlace | ''; label: string }[] {
  const offered = botAccounts(b.account, accounts, routing).flatMap((a) => a.places);
  const places: { id: StartPlace | ''; label: string }[] = [{ id: '', label: 'Out of sight' }];
  for (const p of offered) if (!places.some((x) => x.id === p.place)) places.push({ id: p.place, label: p.label });
  if (b.place && !places.some((x) => x.id === b.place)) places.push({ id: b.place, label: accounts.flatMap((a) => a.places).find((p) => p.place === b.place)?.label ?? b.place });
  return places;
}

/** Does a change to a bot, saying what came of it. */
function op(o: BotOp, report: Pick<Report, 'info' | 'error'>, done?: string): void {
  void botOp(o).then(
    () => done && report.info(done),
    (e: unknown) => report.error(errorText(e)),
  );
}

/** Archive and restore leave the bot's own pause setting alone. One on another of your machines is
 *  restored only there, so archiving it offers no Undo. */
export async function setBotArchived(b: BotItem, archived: boolean, report: Report | null): Promise<void> {
  await botOp({ op: 'archive', id: b.id, archived });
  const message = archived ? `Archived ${b.name}.` : `Restored ${b.name}.${b.paused ? ' It stays paused.' : ''}`;
  if (!report?.undo || b.id.startsWith('@')) return report?.info(message);
  report.undo({
    message,
    icon: archived ? 'archive' : 'arrow-back-up',
    undo: () => op({ op: 'archive', id: b.id, archived: !archived }, report, archived ? `Restored ${b.name}.` : `Archived ${b.name}.`),
  });
}

/** What deleting a bot does, said as it's asked: its session, when it has one, is marked done
 *  once its turn is over (bots/mod.rs `Op::Remove`, runner.rs `leaving`), its notes are kept, and
 *  the schedules that wake it (its watch among them) go with it, those this version can't read too
 *  (schedules/unread.rs). */
export function deleteWords(b: Pick<BotItem, 'id' | 'triggers' | 'session'>, schedules: readonly ScheduleItem[] | undefined, unread: readonly UnreadSchedule[] = []): string {
  return deleteSaid(b, [...triggersOf(b, schedules).map((s) => `“${s.name}”`), ...unread.filter((u) => u.bot === b.id).map((u) => `“${u.name ?? u.id ?? `entry ${u.entry}`}”`)]);
}

function deleteSaid(b: Pick<BotItem, 'session'>, names: readonly string[]): string {
  const going = names.length === 0 ? '' : ` ${names.length === 1 ? 'The schedule that wakes it' : `The ${names.length} schedules that wake it`}, ${names.join(', ')}, ${names.length === 1 ? 'is' : 'are'} deleted with it.`;
  const kept = b.session ? 'Its session is marked done once its turn is over, and its notes stay in its folder.' : 'Its notes stay in its folder.';
  return `${kept}${going}`;
}

/** `deleteWords` for a bot on another of your machines (`machine`), with the schedules that wake it
 *  as that machine has them (`botSchedules`), since a linked bot's card doesn't. */
export function deleteWordsThere(b: Pick<BotItem, 'session'>, machine: string, wakes: readonly Pick<Schedule, 'name'>[]): string {
  return `It’s deleted on ${machine}, where it lives. ${deleteSaid(b, wakes.map((s) => `“${s.name}”`))}`;
}

/** Deletes a bot and the schedules that wake it, those you were shown (`deleteWords`, by the same
 *  bot and schedules): one that began to wake it since stops it, and you're asked again (bots/mod.rs
 *  `Op::Remove`'s `shown`). */
export function deleteBot(b: Pick<BotItem, 'id' | 'triggers'>, schedules: readonly ScheduleItem[] | undefined, unread: readonly UnreadSchedule[] = []): Promise<unknown> {
  return botOp({ op: 'remove', id: b.id, with_schedules: true, shown: deleteShown(b, schedules, unread) });
}

/** The ids of the schedules `deleteWords` names, as deleting the bot says it was shown them: those
 *  this version can't read among them, where their ids read. */
export function deleteShown(b: Pick<BotItem, 'id' | 'triggers'>, schedules: readonly ScheduleItem[] | undefined, unread: readonly UnreadSchedule[] = []): string[] {
  return [...triggersOf(b, schedules).map((s) => s.id), ...unread.flatMap((u) => (u.bot === b.id && u.id ? [u.id] : []))];
}

/** Pauses a bot, so that only you wake it (`PAUSED_MEANS`), or resumes it: in its own menu and panel
 *  (`botActions`), and in its session's menu (`botSessionActions`). */
function pauseBot(b: { id: string; name: string; paused?: boolean }, report: Pick<Report, 'info' | 'error'>): MenuAction {
  return b.paused
    ? { label: 'Resume bot', run: () => op({ op: 'pause', id: b.id, paused: false }, report, `${b.name} is resumed: its schedules wake it again, and it gets what waited.`) }
    : { label: 'Pause bot', run: () => op({ op: 'pause', id: b.id, paused: true }, report, `${b.name} is paused: only what you write wakes it. Its schedules are skipped, and what others send it waits.`) };
}

/** What the menu of a bot's session now asks of its bot (menus.ts `sessionActions`), on the machine
 *  the bot lives on: a new session takes over from its notes, and it's paused. None for
 *  any other session, an earlier one of a bot's among them. */
export function botSessionActions(lane: Pick<Lane, 'device'>, s: Pick<Session, 'visitor' | 'archived' | 'bot'>, report: Pick<Report, 'info' | 'error'>): { fresh?: MenuAction; pauseBot?: MenuAction } {
  const b = s.bot;
  if (!b?.current || s.archived || s.visitor || lane.device) return {};
  return {
    fresh: { label: 'Start afresh', run: () => op({ op: 'fresh', id: b.id }, report, `A new session takes over for ${b.name}, going on from its notes.`) },
    pauseBot: pauseBot(b, report),
  };
}

/** What's done to a bot from its rows' menus and its panel: start its session afresh, pause it or
 *  let it be woken again, change it (`onEdit`, its dialog) and delete it (`onDelete`, which asks). */
export function botActions(b: BotItem, report: Report, onEdit?: () => void, onDelete?: () => void): { fresh: MenuAction; pause: MenuAction; edit?: MenuAction; remove?: MenuAction } {
  return {
    fresh: { label: b.session ? 'Start afresh' : 'Wake now', run: () => op({ op: 'fresh', id: b.id }, report, b.session ? `A new session takes over for ${b.name}, going on from its notes.` : `${b.name} starts a session, from its standing prompt and notes.`) },
    pause: pauseBot(b, report),
    edit: onEdit && { label: 'Edit bot…', run: onEdit },
    remove: onDelete && { label: 'Delete bot…', run: onDelete },
  };
}

/** What else a bot's menu has where it's offered: Pin to desktop, or Remove from desktop once it's
 *  there (`desktop`, what's pinned; this Mac's bots alone, `botPin`), and on its card on the
 *  desktop, Show in Codealong (`show`). */
export interface BotMenuCan {
  desktop?: ReadonlySet<string>;
  show?: () => void;
  archive?: () => void;
  /** Calls it (menus.ts `callItem`), while voice is on. */
  call?: MenuAction;
  /** Snoozes its live session (DesktopBot.tsx). */
  snooze?: MenuGroup;
}

/** A bot's own menu, where its row is a stand-in (no session to have a session's menu), and its
 *  card on the desktop (DesktopBot.tsx): start one, snooze it, pause it or let it be woken, change
 *  it, delete it, and pin it to the desktop. */
export function botMenu(b: BotItem, report: Report, onEdit?: () => void, onDelete?: () => void, can: BotMenuCan = {}): MenuSpec {
  const show: MenuAction[] = can.show ? [{ label: 'Show in Codealong', run: can.show }] : [];
  const archive = can.archive ? [{ label: 'Archive bot…', run: can.archive }] : [];
  // One on another of your machines is called from here, but woken, paused and restored there, and
  // not pinned here.
  if (b.id.startsWith('@')) return sections(can.call && b.archivedAt == null ? [can.call] : [], [...show, ...archive, ...(onEdit ? [{ label: 'Edit bot…', run: onEdit }] : []), ...(onDelete ? [{ label: 'Delete bot…', run: onDelete }] : [])]);
  const desktop: MenuAction[] = can.desktop ? [desktopItem('bot', b.id, can.desktop, report)] : [];
  if (b.archivedAt != null) return [...show, ...(can.desktop?.has('bot:' + b.id) ? desktop : []), ...(onDelete ? [{ label: 'Delete bot…', run: onDelete }] : [])];
  const acts = botActions(b, report, onEdit, onDelete);
  return sections([acts.fresh, ...(can.call ? [can.call] : []), ...(can.snooze ? [can.snooze] : []), acts.pause], [...show, ...archive, ...(acts.edit ? [acts.edit] : []), ...desktop, ...(acts.remove ? [acts.remove] : [])]);
}

/** Writes to a bot: its session gets it, or a session starts for it. */
export function sendToBot(b: Pick<BotItem, 'id' | 'name'>, text: string): Promise<unknown> {
  return botOp({ op: 'send', id: b.id, text });
}

/** Whether `s` in `lane` is eligible to be put under a bot as its helper: local, unarchived,
 *  not a visitor copy, not a headless run, and not a bot's own session. */
export function canAttachToBot(lane: Pick<Lane, 'device'>, s: Pick<Session, 'archived' | 'visitor' | 'headless' | 'bot'>): boolean {
  return !lane.device && !s.archived && !s.visitor && !s.headless && !s.bot;
}

/** Whether `s` in `lane` can be made a bot, going on as its first session: as `canAttachToBot`, and
 *  working for nobody but you, a PR's review among them, where Codealong can send to it (the engine's
 *  `check_adopt`). */
export function canBecomeBot(lane: Pick<Lane, 'device' | 'teammate'>, s: Pick<Session, 'archived' | 'visitor' | 'headless' | 'bot' | 'helper' | 'orchestrator' | 'hostApp' | 'movedTo'>): boolean {
  return canAttachToBot(lane, s) && !lane.teammate && !helpsAnAgent(s) && !s.helper?.pr && !s.orchestrator && !s.hostApp && !s.movedTo;
}

/** What a new bot made of your session `s` starts out as, for you to change: named for it, on its
 *  account, with a standing prompt that has it run the work it's on; its later sessions starting
 *  in the repo's main checkout, which outlives the branch it's on (asked 2026-12-22), or where it
 *  is with none on the board, and in a chat of their own for one in no repo. One of a Loud session is
 *  Loud. */
export function botOfSession(s: Pick<Session, 'title' | 'account' | 'loud'>, lane: Lane, lanes: readonly Lane[]): Pick<Bot, 'name' | 'prompt' | 'folder' | 'account' | 'heard'> {
  const main = lanes.find((l) => !l.device && l.origin === 'main' && l.repo === lane.repo && l.project === lane.project);
  return {
    name: s.title,
    prompt: `You run “${s.title}” through to the end. Keep track of what’s done, what’s going on and what’s next. Start a helper for each piece of work that can go on by itself, check what comes back, and keep its branches and pull requests moving. Tell your user when something needs their decision, or the plan changes.`,
    folder: lane.startsChats ? '' : (main ?? lane).path,
    account: s.account,
    ...(s.loud && { heard: 'loud' as const }),
  };
}

/** The bot id `s` is currently a helper of, if any: by explicit attachment (`BotItem.attached`)
 *  or by `Session.helper.parent` pointing to the bot's live session or stand-in key. */
export function helperBotId(bots: readonly BotItem[] | undefined, s: Pick<Session, 'key' | 'helper'>): string | undefined {
  if (!bots?.length) return undefined;
  const attached = bots.find((b) => b.attached?.includes(s.key));
  if (attached) return attached.id;
  const parent = s.helper?.parent;
  if (!parent) return undefined;
  return bots.find((b) => b.session === parent || `${BOT_PREFIX}${b.id}` === parent)?.id;
}

/** Put under bot: lists bots on this Mac (this project's first, then the rest), with the bot `s`
 *  is already under checked and disabled. Undefined when `s` isn't eligible or there are no bots. */
export function underBotMenu(lane: Lane, s: Session, attach: { bots: readonly BotItem[]; run: (botId: string) => void } | undefined): MenuAction | MenuGroup | undefined {
  if (!attach || !canAttachToBot(lane, s) || !attach.bots.length) return undefined;
  const { bots, run: onPick } = attach;
  const current = helperBotId(bots, s);
  const inProject = bots.filter((b) => sameProject(b.project, lane.project));
  const others = bots.filter((b) => !sameProject(b.project, lane.project));
  const entry = (b: BotItem): MenuAction => ({
    label: b.name,
    checked: b.id === current,
    enabled: b.id !== current,
    run: () => onPick(b.id),
  });
  const ordered = [...inProject, ...others];
  if (ordered.length === 1) {
    const only = ordered[0];
    return only.id === current ? undefined : { label: `Put under ${only.name}…`, run: () => onPick(only.id) };
  }
  const items: MenuSpec = inProject.length > 0 && others.length > 0 ? [...inProject.map(entry), 'separator', ...others.map(entry)] : ordered.map(entry);
  return { label: 'Put under bot', items };
}
